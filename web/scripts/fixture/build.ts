import { readFileSync } from "node:fs"
import path from "node:path"

import {
  arrayValue,
  canonical,
  canonicalText,
  compareCodePoints,
  integerValue,
  type JsonObject,
  type JsonValue,
  objectValue,
  parseJson,
  stringValue,
  utf8,
} from "../../src/data/format-v3/json"
import { columns, definition, primaryKey, rowType } from "../../src/data/format-v3/schema"
import { bucket, digest } from "../../src/data/format-v3/sha256"
import { ABILITY_TYPES } from "../../src/domain/abilityTypes"
import { CLASS_MECHANISMS, COLLAB_MECHANISMS } from "../../src/domain/printedMechanisms"

function tables(): string[] {
  const schema = path.resolve(
    import.meta.dirname,
    "../../../carddb/src/sve_carddb/contracts/schema/v3/contract.schema.json",
  )
  const definitions = objectValue(objectValue(parseJson(readFileSync(schema)))["$defs"])
  return arrayValue(objectValue(definitions["Container"])["x-tables"]).map((item) =>
    stringValue(item),
  )
}

function requiredTypes(name: string, version = "4.0.0"): Set<string> {
  const result = new Set<string>()
  const visit = (kind: JsonObject) => {
    const ref = kind["ref"]
    if (typeof ref === "string") {
      result.add(ref)
      for (const item of arrayValue(definition(ref, version)["x-types"] ?? null))
        visit(objectValue(item))
      return
    }
    for (const key of ["array", "nullable"]) {
      const inner = kind[key]
      if (inner !== undefined) visit(objectValue(inner))
    }
  }
  for (const item of arrayValue(definition(name, version)["x-types"] ?? null))
    visit(objectValue(item))
  return result
}
import {
  type Card,
  CARDS,
  type Face,
  type Family,
  KEYWORDS,
  type Printing,
  PROFILE,
  type Region,
  SETS,
  STAMPS,
  SYNTHETIC_VOCABULARY,
  type Text,
  type Vocabulary,
} from "./cards"
import { constructionIndexFiles } from "./construction"

export interface ImageRequest {
  readonly width: number
  readonly height: number
  readonly seed: number
}

type ImageEncoder = (request: ImageRequest) => Promise<Uint8Array>

export interface BuildOptions {
  readonly encodeImage: ImageEncoder
  readonly cards?: readonly Card[]
  readonly dataAsOf?: string
  readonly restrictionAsOf?: string
  readonly restrictionCoverageState?: "complete" | "partial"
  readonly dataVersion?: string
  readonly publishedAt?: string
}

export interface BuiltSnapshot {
  /** Every file of the CDN root, keyed by its path. */
  readonly files: Map<string, Uint8Array>
  readonly manifest: JsonObject
  readonly manifestPath: string
  readonly counts: Readonly<Record<string, number>>
}

const FORMAT = "4.0.0"
const AS_OF = "2026-09-29"
const IMAGE_SIZES = [
  { key: "art_s", purpose: "art", max_width: 160, max_height: 120 },
  { key: "card_l", purpose: "card", max_width: 459, max_height: 641 },
  { key: "card_s", purpose: "card", max_width: 128, max_height: 179 },
] as const
const LANGS = { ja: "ja", zhHant: "zh-Hant", en: "en" } as const
const ARTISTS = ["artist:aoi", "artist:kuro", "artist:shiro"]

type Owner =
  | { readonly kind: "home_set"; readonly id: string }
  | { readonly kind: "global"; readonly id: null }
type Partition = "bootstrap" | "detail" | "history"
const GLOBAL: Owner = { kind: "global", id: null }
const home = (id: string): Owner => ({ kind: "home_set", id })

function textId(lang: string, text: string): string {
  return `t:${lang}:${digest(utf8(text)).slice(7, 23)}`
}

// null < string < integer, then by value: the order the reader requires between rows.
function rank(value: JsonValue | undefined): number {
  return value === null || value === undefined ? 0 : typeof value === "string" ? 1 : 2
}
function compareCell(a: JsonValue | undefined, b: JsonValue | undefined): number {
  const ra = rank(a)
  const rb = rank(b)
  if (ra !== rb) return ra - rb
  if (typeof a === "string" && typeof b === "string") return compareCodePoints(a, b)
  if (typeof a === "number" && typeof b === "number") return a - b
  return 0
}
function byFields(fields: readonly string[]) {
  return (a: JsonObject, b: JsonObject): number => {
    for (const field of fields) {
      const result = compareCell(a[field], b[field])
      if (result !== 0) return result
    }
    return 0
  }
}
const sortRows = (rows: JsonObject[], fields: readonly string[]): JsonObject[] =>
  [...rows].sort(byFields(fields))

interface Fragment {
  readonly table: string
  readonly owner: Owner
  readonly partition: Partition
  readonly rows: JsonObject[]
  readonly bucket?: number
  readonly purpose?: string
  readonly region?: string | null
  readonly segment?: string
  readonly baseKey?: string
  readonly baseSegment?: string
}

/** Accumulates logical rows per (table, owner, partition) and assembles the transport files. */
class Builder {
  readonly units = new Map<string, { lang: string; text: string; bootstrap: boolean }>()
  readonly fragments = new Map<string, Fragment>()
  readonly translationRows = new Map<string, JsonObject>()

  unit(lang: string, text: string, bootstrap = false): string {
    const id = textId(lang, text)
    const existing = this.units.get(id)
    if (existing) {
      if (bootstrap) existing.bootstrap = true
    } else {
      this.units.set(id, { lang, text, bootstrap })
    }
    return id
  }

  push(table: string, owner: Owner, partition: Partition, row: JsonObject): void {
    if (table === "face_revision" && partition !== "detail") row["name_concept_id"] = null
    if (table === "printing")
      for (const face of row["faces_detail"] as JsonObject[]) face["name_concept_id"] = null
    const key = `${table}|${owner.kind}|${owner.id ?? ""}|${partition}`
    const fragment = this.fragments.get(key) ?? { table, owner, partition, rows: [] }
    fragment.rows.push(row)
    this.fragments.set(key, fragment)
  }

  /** A chosen translation row plus the FieldTranslation entry the referencing row embeds. */
  translation(
    idBase: string,
    field: string,
    sourceUnit: string,
    targetLang: string,
    text: string,
    origin: string,
    authority: string,
    lowConfidence: boolean,
    basis: string,
    bootstrap: boolean,
    sourceOwner: JsonObject,
    counterpart: JsonObject | null = null,
  ): JsonObject {
    const id = `tr:${idBase}:${field}:${targetLang}:${sourceUnit}`
    const unit = this.unit(targetLang, text, bootstrap)
    this.translationRows.set(id, {
      id,
      source_unit_id: sourceUnit,
      target_lang: targetLang,
      text_unit_id: unit,
      origin,
      authority,
      low_confidence: lowConfidence,
      annotation_set_id: null,
      annotation_kind: "none",
      bootstrap,
    })
    return {
      field,
      ordinal: null,
      target_lang: targetLang,
      translation_id: id,
      basis,
      source: { owner: sourceOwner, field, ordinal: null },
      counterpart,
    }
  }

  /** zh-Hant and English translations of a label-like text (names of vocabulary, sets, keywords). */
  labelTranslations(
    idBase: string,
    field: string,
    text: Text,
    bootstrap: boolean,
    sourceOwner: JsonObject,
  ): JsonObject[] {
    const source = this.unit(LANGS.ja, text.ja, bootstrap)
    const out: JsonObject[] = []
    if (text.zhHant !== undefined) {
      out.push(
        this.translation(
          idBase,
          field,
          source,
          LANGS.zhHant,
          text.zhHant,
          "project",
          "unofficial",
          false,
          "own_source",
          bootstrap,
          sourceOwner,
        ),
      )
    }
    if (text.en !== undefined) {
      out.push(
        this.translation(
          idBase,
          field,
          source,
          LANGS.en,
          text.en,
          "project",
          "unofficial",
          false,
          "own_source",
          bootstrap,
          sourceOwner,
        ),
      )
    }
    return sortRows(out, ["field", "ordinal", "target_lang"])
  }
}

function regionOf(card: Card, region: Region): boolean {
  return card.printings.some((printing) => printing.region === region)
}

function effectSections(builder: Builder, lang: string, effect: string): JsonObject[] {
  if (effect === "") return []
  return effect
    .split("\n")
    .map((line, ordinal) => ({ ordinal, text_unit_id: builder.unit(lang, line), kind: "rule" }))
}

interface RevisionPlan {
  readonly id: string
  readonly region: Region
  readonly revision: number
  readonly lang: string
  readonly name: string
  readonly effect: string
  readonly current: boolean
  readonly effectiveFrom: string | null
  readonly effectiveUntil: string | null
  readonly changeKind: string
  readonly correctedFrom: string | null
}

function revisionPlans(card: Card, face: Face): RevisionPlan[] {
  const plans: RevisionPlan[] = []
  const errata = card.errata
  if (regionOf(card, "jp") && face.name.ja !== "") {
    if (face.previousEffectJa !== undefined && errata) {
      const effective = errata.effectiveOn <= AS_OF
      plans.push(
        {
          id: `r:${face.id}:jp:1`,
          region: "jp",
          revision: 1,
          lang: LANGS.ja,
          name: face.name.ja,
          effect: face.previousEffectJa,
          current: !effective,
          effectiveFrom: null,
          effectiveUntil: errata.effectiveOn,
          changeKind: "initial",
          correctedFrom: null,
        },
        {
          id: `r:${face.id}:jp:2`,
          region: "jp",
          revision: 2,
          lang: LANGS.ja,
          name: face.name.ja,
          effect: face.effect.ja,
          current: effective,
          effectiveFrom: errata.effectiveOn,
          effectiveUntil: null,
          changeKind: "errata",
          correctedFrom: face.previousEffectJa,
        },
      )
    } else {
      plans.push({
        id: `r:${face.id}:jp:1`,
        region: "jp",
        revision: 1,
        lang: LANGS.ja,
        name: face.name.ja,
        effect: face.effect.ja,
        current: true,
        effectiveFrom: null,
        effectiveUntil: null,
        changeKind: "initial",
        correctedFrom: null,
      })
    }
  }
  if (regionOf(card, "en") && face.name.en !== undefined) {
    plans.push({
      id: `r:${face.id}:en:1`,
      region: "en",
      revision: 1,
      lang: LANGS.en,
      name: face.name.en,
      effect: face.effect.en ?? "",
      current: true,
      effectiveFrom: null,
      effectiveUntil: null,
      changeKind: "initial",
      correctedFrom: null,
    })
  }
  return plans
}

function supportFor(card: Card): JsonObject {
  const status = card.engine
  const missing = status === "missing_dsl"
  const reasons = {
    missing_dsl: ["no_formal_candidate"],
    draft: ["draft_only"],
    reviewed: ["awaiting_engine"],
    engine_passed: [],
    load_rejected: ["schema_rejected"],
  }[status]
  return {
    status,
    dsl_status: missing
      ? null
      : status === "engine_passed"
        ? "verified"
        : status === "load_rejected"
          ? "disputed"
          : status,
    dsl_version: missing ? null : "1.0",
    dsl_id: missing ? null : `dsl:${card.id.slice(2)}`,
    validation_state: status === "engine_passed" ? "fresh" : "not_applicable",
    reasons,
    reason_detail: null,
    program_ref: null,
    ruling_revision_ids: [],
  }
}

function addVocabulary(builder: Builder, kind: string, code: string, text: Text): void {
  builder.push("vocabulary", GLOBAL, "bootstrap", {
    kind,
    code,
    label_unit_id: builder.unit(LANGS.ja, text.ja, true),
    active: true,
    translations: builder.labelTranslations(`vocab:${kind}:${code}`, "label", text, true, {
      kind: "vocabulary",
      vocabulary_kind: kind,
      code,
    }),
  })
  for (const [lang, value] of [
    [LANGS.ja, text.ja],
    [LANGS.zhHant, text.zhHant],
    [LANGS.en, text.en],
  ] as const) {
    if (value === undefined) continue
    builder.push("search_alias", GLOBAL, "bootstrap", {
      kind,
      code,
      lang,
      text: value,
      normalized: value.toLowerCase(),
    })
  }
}

function addSets(builder: Builder, families: Record<string, Family>): void {
  for (const [id, set] of Object.entries(families)) {
    builder.push("product_family", GLOBAL, "bootstrap", {
      id,
      code: set.code,
      public_code: set.publicCode,
      kind: set.kind,
      name_unit_id: builder.unit(LANGS.ja, set.name.ja, true),
      translations: builder.labelTranslations(`family:${set.code}`, "label", set.name, true, {
        kind: "product_family",
        id,
      }),
    })
    for (const region of set.regions) {
      const released = set.code === "pr" ? null : region === "jp" ? "2026-02-01" : "2026-04-01"
      builder.push("product", GLOBAL, "bootstrap", {
        id: `prod:${set.code}-${region}`,
        family_ids: [id],
        region,
        product_code:
          set.code === "pr" ? null : region === "jp" ? set.publicCode : `${set.publicCode}EN`,
        name_unit_id: builder.unit(
          region === "en" && set.name.en !== undefined ? LANGS.en : LANGS.ja,
          region === "en" && set.name.en !== undefined ? set.name.en : set.name.ja,
          true,
        ),
        product_type: set.kind,
        released_on: released,
        date_precision: released === null ? "unknown" : "day",
        date_raw: null,
        translations:
          region === "jp"
            ? builder.labelTranslations(`product:${set.code}-${region}`, "label", set.name, true, {
                kind: "product",
                id: `prod:${set.code}-${region}`,
              })
            : [],
      })
    }
  }
}

function addStamp(builder: Builder): void {
  for (const [id, stamp] of Object.entries(STAMPS)) {
    builder.push("stamp", GLOBAL, "bootstrap", {
      id,
      code: stamp.code,
      series_code: stamp.series,
      text_raw: stamp.text,
      kind: stamp.kind,
      displayed_year: stamp.year,
      review_level: "sampled",
    })
  }
  addVocabulary(builder, "stamp_series", "championship", {
    ja: "チャンピオンシップ",
    zhHant: "冠軍賽",
    en: "Championship",
  })
}

function addKeywords(builder: Builder): void {
  for (const [code, keyword] of Object.entries(KEYWORDS)) {
    builder.push("keyword", GLOBAL, "bootstrap", {
      id: `kw:${code}`,
      code,
      kind: keyword.kind,
      name_unit_id: builder.unit(LANGS.ja, keyword.name.ja, true),
      definition_unit_id: builder.unit(LANGS.ja, keyword.definition.ja),
      actions: [],
      translations: builder.labelTranslations(`keyword:${code}`, "label", keyword.name, true, {
        kind: "keyword",
        id: `kw:${code}`,
      }),
    })
    for (const [lang, value] of [
      [LANGS.ja, keyword.name.ja],
      [LANGS.zhHant, keyword.name.zhHant],
      [LANGS.en, keyword.name.en],
    ] as const) {
      if (value !== undefined)
        builder.push("search_alias", GLOBAL, "bootstrap", {
          kind: "keyword",
          code,
          lang,
          text: value,
          normalized: value.toLowerCase(),
        })
    }
  }
  const schema = {
    parameters: [{ name: "amount", uint: { minimum: 0, maximum: 9 }, variables: ["X"] }],
  }
  builder.push("text_symbol", GLOBAL, "detail", {
    id: "sym:ep",
    code: "ep",
    parameter_schema: schema,
    keyword_id: "kw:evolve",
    spellings: [
      {
        lang: LANGS.en,
        literal_prefix: "EP",
        literal_suffix: "",
        parameter_name: "amount",
        parse_kind: "uint",
      },
      {
        lang: LANGS.ja,
        literal_prefix: "EP",
        literal_suffix: "",
        parameter_name: "amount",
        parse_kind: "uint",
      },
      {
        lang: LANGS.zhHant,
        literal_prefix: "EP",
        literal_suffix: "",
        parameter_name: null,
        parse_kind: "literal",
      },
    ],
    localizations: [
      {
        lang: LANGS.en,
        name: "Evolve points",
        tooltip: "Points spent to evolve",
        copy_pattern: "EP{amount}",
      },
      {
        lang: LANGS.ja,
        name: "進化ポイント",
        tooltip: "進化に使うポイント",
        copy_pattern: "EP{amount}",
      },
      { lang: LANGS.zhHant, name: "進化點數", tooltip: "進化用的點數", copy_pattern: "EP{amount}" },
    ],
  })
}

function standardProfile(region: Region): typeof PROFILE {
  return {
    ...PROFILE,
    region,
    id: `profile:${region}-standard`,
    revisionId: `profrev:${region}-standard-1`,
  }
}

function addRules(builder: Builder, profile: typeof PROFILE): void {
  builder.push("rules_profile", GLOBAL, "bootstrap", {
    id: profile.id,
    region: profile.region,
    format_code: profile.formatCode,
    name_unit_id: builder.unit(LANGS.ja, profile.name.ja, true),
    revisions: [
      {
        id: profile.revisionId,
        effective_from: profile.effectiveFrom,
        effective_until: null,
        cr_version_id: null,
        default_copy_limit: 3,
        construction_rules_ref: null,
      },
    ],
  })
}

interface CardContext {
  readonly builder: Builder
  readonly card: Card
  readonly owner: Owner
  readonly encodeImage: ImageEncoder
  readonly images: Map<string, Uint8Array>
  readonly seed: number
  readonly vocabulary: Vocabulary
  readonly artistIds: Map<string, string>
}

interface FaceRevisions {
  readonly revisions: Map<string, JsonObject>
  readonly currentIds: Set<string>
}

function addFaces(ctx: CardContext): FaceRevisions {
  const { builder, card, owner } = ctx
  const currentByFace = new Map<string, JsonObject[]>()
  const revisions = new Map<string, JsonObject>()
  const currentIds = new Set<string>()
  card.faces.forEach((face, ordinal) => {
    const plans = revisionPlans(card, face)
    const jpSource = plans.find((candidate) => candidate.region === "jp" && candidate.current)
    const current: JsonObject[] = []
    for (const plan of plans) {
      const nameUnit = builder.unit(plan.lang, plan.name, true)
      const effectUnit = builder.unit(plan.lang, plan.effect)
      const translations: JsonObject[] = []
      if (plan.region === "jp") {
        if (face.name.zhHant !== undefined) {
          translations.push(
            builder.translation(
              `${face.id}:jp`,
              "name",
              nameUnit,
              LANGS.zhHant,
              face.name.zhHant,
              "project",
              "unofficial",
              false,
              "own_source",
              true,
              { kind: "face_revision", id: plan.id },
            ),
          )
        }
        if (face.effect.zhHant !== undefined && plan.current) {
          translations.push(
            builder.translation(
              `${face.id}:jp`,
              "effect",
              effectUnit,
              LANGS.zhHant,
              face.effect.zhHant,
              "project",
              "unofficial",
              false,
              "own_source",
              false,
              { kind: "face_revision", id: plan.id },
            ),
          )
        }
        if (face.name.en !== undefined && plan.current) {
          const official = regionOf(card, "en")
          translations.push(
            builder.translation(
              `${face.id}:jp`,
              "name",
              nameUnit,
              LANGS.en,
              face.name.en,
              official ? "official" : "machine",
              official ? "sve_official" : "unofficial",
              !official,
              official ? "official_counterpart" : "own_source",
              true,
              { kind: "face_revision", id: plan.id },
              official
                ? {
                    owner: {
                      kind: "face_revision",
                      id: plans.find((p) => p.region === "en")?.id ?? null,
                    },
                    field: "name",
                    ordinal: null,
                  }
                : null,
            ),
          )
          if (face.effect.en !== undefined) {
            translations.push(
              builder.translation(
                `${face.id}:jp`,
                "effect",
                effectUnit,
                LANGS.en,
                face.effect.en,
                official ? "official" : "machine",
                official ? "sve_official" : "unofficial",
                !official,
                official ? "official_counterpart" : "own_source",
                false,
                { kind: "face_revision", id: plan.id },
                official
                  ? {
                      owner: {
                        kind: "face_revision",
                        id: plans.find((p) => p.region === "en")?.id ?? null,
                      },
                      field: "effect",
                      ordinal: null,
                    }
                  : null,
              ),
            )
          }
        }
      } else if (face.name.zhHant !== undefined && jpSource) {
        // The EN face shows the same Traditional Chinese rows the JP face chose.
        const jaName = builder.unit(jpSource.lang, jpSource.name, true)
        translations.push(
          builder.translation(
            `${face.id}:jp`,
            "name",
            jaName,
            LANGS.zhHant,
            face.name.zhHant,
            "project",
            "unofficial",
            false,
            "jp_source",
            true,
            {
              kind: "face_revision",
              id: jpSource.id,
            },
          ),
        )
        if (face.effect.zhHant !== undefined) {
          translations.push(
            builder.translation(
              `${face.id}:jp`,
              "effect",
              builder.unit(jpSource.lang, jpSource.effect),
              LANGS.zhHant,
              face.effect.zhHant,
              "project",
              "unofficial",
              false,
              "jp_source",
              false,
              {
                kind: "face_revision",
                id: jpSource.id,
              },
            ),
          )
        }
      }
      const row: JsonObject = {
        id: plan.id,
        face_id: face.id,
        region: plan.region,
        revision: plan.revision,
        effective_from: plan.effectiveFrom,
        effective_until: plan.effectiveUntil,
        temporal_status:
          plan.effectiveFrom === null && plan.effectiveUntil === null ? "unknown" : "known",
        change_kind: plan.changeKind,
        name_unit_id: nameUnit,
        effect_unit_id: effectUnit,
        class_code: card.class,
        type_code: face.type,
        cost: face.cost,
        attack: face.attack,
        defense: face.defense,
        traits: [...face.traits].sort(compareCodePoints),
        titles: [...(face.titles ?? [])],
        special_kinds: [],
        sections: effectSections(builder, plan.lang, plan.effect),
        translations: sortRows(translations, ["field", "ordinal", "target_lang"]),
        corrections:
          plan.correctedFrom === null
            ? []
            : [
                {
                  field: "effect",
                  corrected_from: plan.correctedFrom,
                  is_corrected: true,
                  reason: card.errata?.reasonJa ?? "",
                  source_url: null,
                },
              ],
      }
      builder.push("face_revision", owner, plan.current ? "bootstrap" : "history", row)
      revisions.set(plan.id, row)
      if (plan.current) currentIds.add(plan.id)
      if (plan.current)
        current.push({
          region: plan.region,
          revision_id: plan.id,
          basis: plan.effectiveFrom === null ? "latest_adopted_wording" : "dated_effective",
        })
    }
    currentByFace.set(face.id, sortRows(current, ["region"]))
    builder.push("face", owner, "bootstrap", {
      id: face.id,
      card_id: card.id,
      ordinal,
      side: face.side,
      current: currentByFace.get(face.id) ?? [],
      wording: [],
    })
    for (const plan of plans) {
      if (!plan.current) continue
      const rulesName = `rn:${plan.region}:${face.id}`
      builder.push("rules_name", GLOBAL, "detail", {
        id: rulesName,
        region: plan.region,
        official_name: plan.name,
      })
      builder.push("face_rules_name", GLOBAL, "detail", {
        face_id: face.id,
        region: plan.region,
        rules_name_id: rulesName,
        role: "primary",
      })
    }
  })
  return { revisions, currentIds }
}

async function addImages(
  ctx: CardContext,
  printing: Printing,
  face: Face,
  ordinal: number,
): Promise<void> {
  const { builder, owner, encodeImage, images } = ctx
  const state = printing.image ?? "approved"
  const imageId = `img:${printing.id.slice(2)}:${String(ordinal)}`
  builder.push("image_asset", GLOBAL, "detail", {
    id: imageId,
    source_src_raw: `/synthetic/${printing.cardNo}-${String(ordinal)}.png`,
    source_url: `https://example.invalid/cards/${printing.cardNo}-${String(ordinal)}.png`,
    width: state === "missing" ? null : 459,
    height: state === "missing" ? null : 641,
    format: state === "missing" ? null : "png",
  })
  const media: JsonObject = {
    printing_id: printing.id,
    face_id: face.id,
    image_id: imageId,
    publication_state: state === "approved" ? "approved" : "pending",
    availability: state === "missing" ? "missing" : state === "pending" ? "unfetched" : "available",
    card_version: state === "approved" ? 1 : null,
    art_version: state === "approved" ? 1 : null,
    variants: [],
  }
  builder.push("printing_image", owner, "detail", media)
  if (state !== "approved") return
  for (const size of IMAGE_SIZES) {
    const bytes = await encodeImage({
      width: size.max_width,
      height: size.max_height,
      seed:
        ctx.seed * 8 +
        ordinal * 3 +
        (printing.variant === "alt" ? 1 : printing.variant === "signed" ? 2 : 0),
    })
    images.set(
      `images/${size.key}/${String(printing.intId)}${ordinal === 0 ? "" : `-f${String(ordinal)}`}.webp`,
      bytes,
    )
    ;(media["variants"] as JsonObject[]).push({
      size_key: size.key,
      width: size.max_width,
      height: size.max_height,
    })
    builder.push("image_variant", GLOBAL, "detail", {
      image_id: imageId,
      size_key: size.key,
      format: "webp",
      width: size.max_width,
      height: size.max_height,
      bytes: bytes.length,
    })
  }
}

function artistFor(ctx: CardContext, face: Face, index: number): string | null {
  if (face.illustrator === undefined) {
    return ARTISTS[(ctx.seed + index) % ARTISTS.length] ?? ""
  }
  let id = ctx.artistIds.get(face.illustrator)
  if (id === undefined) {
    id = `artist:${String(ctx.artistIds.size + 1)}`
    ctx.artistIds.set(face.illustrator, id)
  }
  return id
}

function artistRows(artistId: string | null, region: string): JsonObject[] {
  return artistId === null ? [] : [{ artist_id: artistId, role: `illustration_${region}` }]
}

async function addPrintings(ctx: CardContext, faces: FaceRevisions): Promise<void> {
  const { builder, card, owner } = ctx
  for (const [index, printing] of card.printings.entries()) {
    const frame = printing.variant === "standard" ? "normal" : "alt"
    const facesBootstrap: JsonObject[] = []
    const facesDetail: JsonObject[] = []
    for (const [ordinal, face] of card.faces.entries()) {
      const artId = `art:${printing.id.slice(2)}:${String(ordinal)}`
      builder.push("art", owner, "detail", {
        id: artId,
        card_id: card.id,
        face_id: face.id,
        classification: printing.variant === "standard" ? "base" : "alternate",
        review_level: "unreviewed",
        regions: [printing.region],
        artists: artistRows(artistFor(ctx, face, index), printing.region),
      })
      facesBootstrap.push({
        face_id: face.id,
        art_id: artId,
        frame_code: frame,
        signed: printing.variant === "signed" ? true : null,
        embellishment_state: "unreviewed",
        stamps:
          printing.stamp === undefined
            ? []
            : [{ stamp_id: printing.stamp, position: null, color: null }],
        name_unit_id: null,
        name_translations: [],
      })
      // A printing carries the text it was printed with: printings an erratum lists were made
      // before it, so they show revision 1, not the current wording.
      const prefix = `r:${face.id}:${printing.region}:`
      const printedBeforeErrata =
        card.errata !== undefined && card.errata.printings.includes(printing.id)
      const revisionId = printedBeforeErrata
        ? `${prefix}1`
        : [...faces.revisions.keys()].find(
            (id) => id.startsWith(prefix) && faces.currentIds.has(id),
          )
      const revision = revisionId === undefined ? undefined : faces.revisions.get(revisionId)
      const lang = printing.region === "jp" ? LANGS.ja : LANGS.en
      const nameText = printing.region === "jp" ? face.name.ja : (face.name.en ?? "")
      facesDetail.push({
        face_ordinal: ordinal,
        printed_name_unit_id: revision ? builder.unit(lang, nameText, true) : null,
        printed_effect_unit_id: revision ? (revision["effect_unit_id"] ?? null) : null,
        flavor_unit_id: face.flavor === undefined ? null : builder.unit(lang, face.flavor),
        printed_text_state: revision ? (index === 0 ? "verified" : "derived_no_errata") : "unknown",
        observations: revision
          ? [
              {
                revision_id: revisionId ?? null,
                state: "available",
                source_url: "https://example.invalid/synthetic-observation",
              },
            ]
          : [],
        sections: revision ? (revision["sections"] ?? []) : [],
        stamps: [],
        translations: [],
        corrections: [],
      })
      await addImages(ctx, printing, face, ordinal)
    }
    builder.push("printing", owner, "bootstrap", {
      id: printing.id,
      card_id: card.id,
      region: printing.region,
      card_no: printing.cardNo,
      card_no_state: "official",
      catalog_state: "official",
      listing_confidence: null,
      review_level: "unreviewed",
      reference_urls: [],
      variant_key: printing.variant,
      rarity_code: printing.rarity,
      rarity_badge: printing.badge ?? null,
      leader_name_frame: null,
      reprint: printing.reprint === true ? true : null,
      stamp: null,
      serial: null,
      printed_code: null,
      manual_name_unit_id: null,
      manual_type_code: null,
      manual_available_on: null,
      manual_date_precision: null,
      official_format: printing.region === "en" ? (printing.officialFormat ?? "Any") : null,
      rarity_raw:
        printing.rarity === null
          ? ""
          : (ctx.vocabulary.rarities[printing.rarity]?.ja ?? printing.rarity),
      premium: printing.premium ?? (printing.variant === "signed" ? true : null),
      serial_total: null,
      int_id: printing.intId,
      decklog_available: true,
      decklog_verification: "unverified",
      decklog_source_url: null,
      decklog_checked_on: null,
      faces: facesBootstrap,
      // Only the detail column partition carries these; the encoder picks columns by name.
      faces_detail: facesDetail,
    })
    builder.push("printing_product", owner, "bootstrap", {
      printing_id: printing.id,
      product_id: printing.product,
      available_on: null,
      date_precision: null,
      date_raw: null,
      inclusion_kind: "pack",
      note_unit_id: null,
      first_inclusion_state: index === 0 ? "first" : "reprint",
    })
  }
}

async function addCard(ctx: CardContext): Promise<void> {
  const { builder, card, owner } = ctx
  const faces = addFaces(ctx)
  await addPrintings(ctx, faces)
  const regions: JsonObject[] = []
  for (const region of ["jp", "en"] as const) {
    if (!regionOf(card, region)) continue
    const first = card.printings.find((printing) => printing.region === region)
    const mapping =
      region === "en" ? (card.mapping === "confirmed" ? "confirmed" : "unmapped") : card.mapping
    regions.push({
      region,
      release_state: "released",
      mapping_state: mapping,
      availability_override_as_of: null,
      mapping_as_of: mapping === "confirmed_none" || mapping === "pending" ? "2026-09-01" : null,
      mapping_scope: mapping === "confirmed_none" ? "BP01EN" : null,
      default_printing_id: first?.id ?? null,
      default_method: "lowest_rarity",
      deck_role:
        card.faces[0]?.type === "leader"
          ? "leader"
          : card.faces[0]?.type === "evolved"
            ? "evolve"
            : card.faces[0]?.type === "token"
              ? "extra"
              : "main",
      debut_product_ids: first ? [first.product] : [],
      debut_state: first ? "known" : "unknown",
    })
  }
  // Alias codes are the card id without its `c:` prefix, because Code allows no colon.
  for (const alias of card.aliases ?? []) {
    builder.push("search_alias", GLOBAL, "bootstrap", {
      kind: "card",
      code: card.id.slice(2),
      lang: alias.lang,
      text: alias.text,
      normalized: alias.text.toLowerCase(),
    })
  }
  const printedRegions = [...new Set(card.printings.map((printing) => printing.region))]
  builder.push("card", owner, "bootstrap", {
    id: card.id,
    layout: card.layout,
    identity_state: "confirmed",
    home_set_id: card.set,
    engine_supported:
      card.engine !== "missing_dsl" ||
      !card.faces.some((face) => face.effect.ja.trim() || face.effect.en?.trim()),
    faces: card.faces.map((face) => face.id),
    regions: sortRows(regions, ["region"]),
    // Leading packs are the exporter's rule; here every single-region card is exclusive.
    exclusive_regions: printedRegions.length === 1 ? printedRegions : [],
  })
  builder.push("card_engine_support", owner, "bootstrap", {
    card_id: card.id,
    shared: supportFor(card),
    overrides: [],
    region_blocks: card.enBlock
      ? [{ region: "en", reasons: [...card.enBlock].sort(compareCodePoints) }]
      : [],
  })
  for (const keyword of card.keywords ?? []) {
    builder.push("mechanic_projection", owner, "bootstrap", {
      card_id: card.id,
      keyword_id: `kw:${keyword.code}`,
      scope: "shared",
      relations: [keyword.relation],
      actions: [],
    })
  }
  if (card.coverage !== undefined && card.coverage !== "none") {
    const complete = card.coverage === "complete"
    builder.push("card_mechanic_coverage", owner, "bootstrap", {
      card_id: card.id,
      scope: "shared",
      complete_all: complete,
      complete_mode: "include",
      complete_keyword_ids: complete
        ? []
        : [...new Set((card.keywords ?? []).map((keyword) => `kw:${keyword.code}`))].sort(
            compareCodePoints,
          ),
      partial_mode: "include",
      partial_keyword_ids: [],
      has_complete_keyword_ids: [],
      ability_types: (card.keywords ?? [])
        .filter(
          (keyword) =>
            keyword.relation === "has" && ABILITY_TYPES.some((code) => code === keyword.code),
        )
        .map((keyword) => keyword.code)
        .sort(compareCodePoints),
      ability_types_complete: complete,
      printed_mechanisms: [],
      checked_mechanisms: complete ? [...CLASS_MECHANISMS, ...COLLAB_MECHANISMS].sort() : [],
    })
  }
  for (const related of card.related ?? []) {
    builder.push("card_related", owner, "detail", {
      from_card_id: card.id,
      to_card_id: related.to,
      relation: related.relation,
      suggested_count: related.relation === "produces_token" ? 3 : null,
      applicable_regions: null,
    })
  }
  for (const qa of card.qa ?? []) {
    const count = qa.revisions ?? 1
    const versionIds = Array.from({ length: count }, (_, i) => `${qa.id}:v${String(i + 1)}`)
    builder.push("qa", GLOBAL, "detail", {
      id: qa.id,
      region: "jp",
      official_number: qa.number,
      source_url: `https://example.invalid/qa/${qa.number}`,
      current_version_id: versionIds.at(-1) ?? null,
    })
    versionIds.forEach((versionId, i) => {
      const questionUnit = builder.unit(
        LANGS.ja,
        i === 0 ? qa.question.ja : `${qa.question.ja}（改訂${String(i + 1)}）`,
      )
      const answerUnit = builder.unit(
        LANGS.ja,
        i === 0 ? qa.answer.ja : `${qa.answer.ja}（改訂${String(i + 1)}）`,
      )
      const translations: JsonObject[] = []
      if (i === count - 1) {
        if (qa.question.zhHant !== undefined)
          translations.push(
            builder.translation(
              versionId,
              "question",
              questionUnit,
              LANGS.zhHant,
              qa.question.zhHant,
              "project",
              "unofficial",
              false,
              "own_source",
              false,
              { kind: "qa_version", id: versionId },
            ),
          )
        if (qa.answer.zhHant !== undefined)
          translations.push(
            builder.translation(
              versionId,
              "answer",
              answerUnit,
              LANGS.zhHant,
              qa.answer.zhHant,
              "project",
              "unofficial",
              false,
              "own_source",
              false,
              { kind: "qa_version", id: versionId },
            ),
          )
      }
      builder.push("qa_version", GLOBAL, "detail", {
        id: versionId,
        qa_id: qa.id,
        revision: i + 1,
        published_on: qa.publishedOn ?? "2026-05-01",
        updated_on: i === 0 ? null : "2026-06-01",
        date_raw: null,
        question_unit_id: questionUnit,
        answer_unit_id: answerUnit,
        state: "active",
        cards: [...(qa.cards ?? [card.id])].sort(compareCodePoints),
        translations: sortRows(translations, ["field", "ordinal", "target_lang"]),
      })
    })
  }
  if (card.errata) {
    const face = card.faces[0]
    const changes =
      card.errata.changes ??
      (face?.previousEffectJa !== undefined
        ? [
            {
              face_id: face.id,
              field: "effect",
              wording_translations:
                face.previousEffectZh && face.effect.zhHant
                  ? [
                      {
                        lang: "zh-Hant",
                        before: face.previousEffectZh,
                        after: face.effect.zhHant,
                        origin: "machine",
                        low_confidence: false,
                      },
                    ]
                  : [],
              before: face.previousEffectJa,
              after: face.effect.ja,
            },
          ]
        : [])
    if (changes.length) {
      builder.push("errata", GLOBAL, "detail", {
        id: card.errata.id,
        region: "jp",
        official_url: `https://example.invalid/errata/${card.errata.id.slice(7)}`,
        versions: [
          {
            id: `${card.errata.id}:v1`,
            revision: 1,
            announced_on: card.errata.announcedOn,
            effective_on: card.errata.effectiveOn,
            date_raw: null,
            reason_unit_id: builder.unit(LANGS.ja, card.errata.reasonJa),
            exchange_offered: null,
            changes: [...changes],
            printings: [...card.errata.printings]
              .sort(compareCodePoints)
              .map((printingId) => ({ printing_id: printingId, scope: "listed" })),
          },
        ],
      })
    }
  }
  if (card.ban) {
    const region = card.ban.region ?? PROFILE.region
    builder.push("restriction", GLOBAL, "bootstrap", {
      id: `restr:${card.id.slice(2)}`,
      profile_id: standardProfile(region).id,
      announced_on: card.ban.announcedOn,
      effective_from: card.ban.effectiveFrom,
      effective_until: card.ban.effectiveUntil ?? null,
      kind: "copy_limit",
      state: card.ban.state,
      max_copies: card.ban.maxCopies,
      max_selected_groups: null,
      members: [
        {
          rules_name_id: `rn:${region}:${card.faces[0]?.id ?? ""}`,
          choice_option: 0,
          deck_scope: "all",
        },
      ],
    })
  }
}

function fragmentsOf(builder: Builder, table: string): JsonObject[] {
  return [...builder.fragments.values()]
    .filter((fragment) => fragment.table === table)
    .flatMap((fragment) => fragment.rows)
}

/** Encode a logical object as the tuple of a fixed row or nested type. */
function encodeRow(name: string, row: JsonObject): JsonValue[] {
  const kinds = definition(name)["x-types"] as JsonObject[]
  return columns(name).map((column, index) => {
    const value = row[column]
    if (value === undefined) throw new Error(`${name}.${column} missing`)
    return encodeValue(kinds[index] ?? {}, value, `${name}.${column}`)
  })
}
function encodeValue(kind: JsonObject, value: JsonValue, where: string): JsonValue {
  if ("nullable" in kind)
    return value === null ? null : encodeValue(objectValue(kind["nullable"]), value, where)
  if ("array" in kind) {
    if (!Array.isArray(value)) throw new Error(`${where} should be an array`)
    return value.map((item) => encodeValue(objectValue(kind["array"]), item, where))
  }
  if ("ref" in kind) return encodeRow(stringValue(kind["ref"]), objectValue(value))
  return value
}

interface FileSpec {
  readonly key: string
  readonly role: "bootstrap" | "text" | "config" | "images" | "programs"
  readonly fragments: Fragment[]
  readonly dependencies: string[]
}

function fileKeyFor(fragment: Fragment): string {
  const purpose = fragment.purpose ?? "catalog"
  const segment = fragment.segment ?? "shared"
  const family = fragment.owner.id
    ? `family-${encodeURIComponent(fragment.owner.id)}`
    : segment.startsWith("family-")
      ? `family-${encodeURIComponent(segment.split(":band-")[0]?.slice(7) ?? "")}`
      : "shared"
  const band = purpose === "catalog" ? "0" : (/:band-([0-9]+)$/.exec(segment)?.[1] ?? "0")
  return `${purpose}/${fragment.region ?? "shared"}/${family}/${band}`
}

function buildContainer(
  spec: FileSpec,
  bootstrapRefs: ReadonlyMap<string, JsonObject>,
): JsonObject {
  const types = new Set<string>()
  const tableFragments = new Map<string, JsonValue[]>()
  for (const fragment of spec.fragments) {
    const name = rowType(fragment.table, fragment.partition)
    for (const nested of requiredTypes(name)) types.add(nested)
    const source = fragment.baseKey ? bootstrapRefs.get(fragment.baseKey) : undefined
    if (fragment.baseKey && !source) throw new Error("fixture exact base missing")
    const base = source
      ? {
          file: source,
          table: fragment.table,
          owner: fragment.owner,
          partition: "bootstrap",
          segment: fragment.baseSegment ?? null,
        }
      : null
    const entry: JsonValue[] = [
      [fragment.owner.kind, fragment.owner.id],
      fragment.partition,
      fragment.segment ?? "shared",
      base,
      fragment.rows.map((row) => encodeRow(name, row)),
    ]
    tableFragments.set(fragment.table, [...(tableFragments.get(fragment.table) ?? []), entry])
  }
  const typesOut: JsonObject = {}
  for (const name of [...types].sort(compareCodePoints))
    typesOut[name] = {
      columns: definition(name)["x-columns"] ?? null,
      items: definition(name)["x-types"] ?? null,
    }
  return {
    format_version: FORMAT,
    types: typesOut,
    tables: Object.fromEntries([...tableFragments].sort(([a], [b]) => compareCodePoints(a, b))),
  }
}

function familyFragments(input: Iterable<Fragment>): {
  fragments: Fragment[]
  sharedDependencies: Map<string, Set<string>>
} {
  const original = [...input]
  const rowsOf = (table: string) => original.filter((f) => f.table === table).flatMap((f) => f.rows)
  const prints = new Map(rowsOf("printing").map((r) => [stringValue(r["id"]), r]))
  const cards = new Map(rowsOf("card").map((r) => [stringValue(r["id"]), r]))
  const faces = new Map(rowsOf("face").map((r) => [stringValue(r["id"]), r]))
  const visible = new Map<string, Set<string>>()
  for (const printing of prints.values()) {
    const card = stringValue(printing["card_id"])
    const values = visible.get(card) ?? new Set<string>()
    values.add(stringValue(printing["region"]))
    visible.set(card, values)
  }
  const defaults = new Set(
    [...cards.values()].flatMap((r) =>
      (r["regions"] as JsonObject[]).map((v) => v["default_printing_id"]),
    ),
  )
  const dictionaries = new Set(["text_unit", "translation", "annotation_set", "annotation_concept"])
  const dictionary = new Map(
    [...dictionaries].map((t) => [t, new Map(rowsOf(t).map((r) => [stringValue(r["id"]), r]))]),
  )
  const groups = new Map<string, Fragment>()
  const add = (fragment: Fragment) => {
    const key = canonicalText([
      fileKeyFor(fragment),
      fragment.table,
      fragment.owner,
      fragment.partition,
      fragment.segment ?? null,
    ])
    const previous = groups.get(key)
    groups.set(
      key,
      previous ? { ...previous, rows: [...previous.rows, ...fragment.rows] } : fragment,
    )
  }
  for (const fragment of original)
    for (const row of fragment.rows) {
      const table = fragment.table
      if (dictionaries.has(table) && table !== "annotation_concept") continue
      let purpose = ["image_asset", "image_variant", "printing_image"].includes(table)
        ? "images"
        : table === "annotation_concept"
          ? "catalog"
          : fragment.partition === "history"
            ? "history"
            : [
                  "card",
                  "face",
                  "face_revision",
                  "product_family",
                  "vocabulary",
                  "keyword",
                  "search_alias",
                ].includes(table)
              ? "catalog"
              : table === "printing"
                ? defaults.has(row["id"])
                  ? "catalog"
                  : "print"
                : [
                      "printing_product",
                      "art",
                      "artist",
                      "stamp",
                      "digital_art_link",
                      "digital_art_coverage",
                    ].includes(table)
                  ? "print"
                  : table === "product"
                    ? "product"
                    : [
                          "card_related",
                          "face_rules_name",
                          "card_engine_support",
                          "rules_name",
                          "rules_profile",
                          "restriction",
                          "mechanic_projection",
                          "card_mechanic_coverage",
                          "identity_change",
                          "digital_link",
                          "digital_link_coverage",
                          "digital_card",
                          "digital_art",
                          "voice",
                          "card_voice",
                          "card_route_alias",
                          "route_override",
                        ].includes(table)
                      ? "engine"
                      : "detail"
      const parent =
        typeof row["printing_id"] === "string" ? prints.get(row["printing_id"]) : undefined
      const region =
        purpose === "images" || dictionaries.has(table)
          ? null
          : typeof row["region"] === "string"
            ? row["region"]
            : parent
              ? stringValue(parent["region"])
              : null
      const family = fragment.owner.id ? `family-${fragment.owner.id}` : "shared"
      const entity =
        table === "face_revision"
          ? faces.get(stringValue(row["face_id"]))?.["card_id"]
          : table === "card"
            ? row["id"]
            : table === "printing"
              ? row["id"]
              : (row["printing_id"] ??
                row["card_id"] ??
                row["from_card_id"] ??
                row["art_id"] ??
                row["image_id"])
      const key =
        entity !== undefined ? [entity ?? null] : primaryKey(table).map((k) => row[k] ?? null)
      const width =
        purpose === "images"
          ? fragment.owner.id
            ? 32
            : 1
          : fragment.owner.id
            ? ["BP01", "CP04"].includes(fragment.owner.id)
              ? 32
              : 64
            : purpose === "detail" && region === null
              ? 4
              : 8
      const band = purpose === "catalog" ? 0 : Math.floor(bucket(key, 64) / width)
      const segment = purpose === "catalog" ? family : `${family}:band-${String(band)}`
      const part = dictionaries.has(table)
        ? table === "annotation_concept"
          ? "bootstrap"
          : "detail"
        : fragment.partition
      const base = { ...fragment, purpose, region, segment, partition: part, rows: [row] }
      if (table === "card" || table === "face") {
        const cardId = table === "card" ? stringValue(row["id"]) : stringValue(row["card_id"])
        const card = cards.get(cardId)
        for (const value of (card?.["regions"] ?? []) as JsonObject[]) {
          const selected = stringValue(value["region"])
          purpose = visible.get(cardId)?.has(selected) ? "catalog" : "region-state"
          const scoped = { ...row }
          for (const field of table === "card" ? ["regions"] : ["current", "wording"])
            scoped[field] = (row[field] as JsonObject[]).filter((r) => r["region"] === selected)
          add({
            ...base,
            purpose,
            region: selected,
            segment:
              purpose === "catalog"
                ? family
                : `${family}:band-${String(Math.floor(bucket([cardId], 64) / (fragment.owner.id ? (["BP01", "CP04"].includes(fragment.owner.id) ? 32 : 64) : 8)))}`,
            rows: [scoped],
          })
        }
      } else add(base)
    }
  const split: Fragment[] = []
  for (const fragment of groups.values()) {
    const sorted = sortRows(fragment.rows, primaryKey(fragment.table))
    if (
      ["printing", "face_revision"].includes(fragment.table) &&
      fragment.partition === "bootstrap"
    ) {
      split.push({
        ...fragment,
        rows: sorted.map((row) => {
          const { faces_detail: _detail, ...rest } = row
          return fragment.table === "face_revision"
            ? {
                ...rest,
                translations: (row["translations"] as JsonObject[]).filter(
                  (r) => r["field"] === "name",
                ),
              }
            : rest
        }),
      })
      split.push({
        ...fragment,
        purpose: fragment.table === "printing" ? "print-detail" : "detail",
        partition: "detail",
        baseKey: fileKeyFor(fragment),
        baseSegment: fragment.segment ?? "shared",
        segment: `${fragment.purpose ?? "catalog"}:${fragment.segment ?? "shared"}`,
        rows: sorted.map((row, i) =>
          fragment.table === "printing"
            ? { row_index: i, faces: row["faces_detail"] ?? [] }
            : {
                ...row,
                row_index: i,
                translations: (row["translations"] as JsonObject[]).filter(
                  (r) => r["field"] !== "name",
                ),
              },
        ),
      })
    } else split.push({ ...fragment, rows: sorted })
  }
  const groupsByFile = new Map<string, Fragment[]>()
  for (const fragment of split)
    groupsByFile.set(fileKeyFor(fragment), [
      ...(groupsByFile.get(fileKeyFor(fragment)) ?? []),
      fragment,
    ])
  const sharedDependencies = new Map<string, Set<string>>()
  const shared = new Map<string, { sample: Fragment; rows: Map<string, JsonObject> }>()
  const sharedScope = (selection: JsonObject): Fragment | undefined => {
    if (
      selection["field"] === "name" ||
      selection["target_lang"] !== "zh-Hant" ||
      !["own_source", "jp_source"].includes(stringValue(selection["basis"]))
    )
      return
    const source = objectValue(objectValue(selection["source"])["owner"])
    const table = source["kind"] === "printing_face" ? "printing" : "face_revision"
    const origin = original.find(
      (f) => f.table === table && f.rows.some((r) => r["id"] === source["id"]),
    )
    const row = origin?.rows.find((r) => r["id"] === source["id"])
    if (!origin || !row || row["region"] !== "jp") return
    const entity =
      table === "printing" ? row["id"] : faces.get(stringValue(row["face_id"]))?.["card_id"]
    const width = origin.owner.id ? (["BP01", "CP04"].includes(origin.owner.id) ? 32 : 64) : 8
    const band = Math.floor(bucket([entity ?? null], 64) / width)
    return {
      ...origin,
      purpose: "translation",
      region: null,
      owner: GLOBAL,
      partition: "detail",
      segment: `${origin.owner.id ? `family-${origin.owner.id}` : "shared"}:band-${String(band)}`,
      rows: [],
    }
  }
  const selections = (value: JsonValue): JsonObject[] => {
    if (Array.isArray(value)) return value.flatMap(selections)
    if (value === null || typeof value !== "object") return []
    return [
      ...("translation_id" in value && "source" in value ? [value] : []),
      ...Object.values(value).flatMap(selections),
    ]
  }
  const added: Fragment[] = []
  const dictionaryClosure = (roots: readonly JsonObject[], external: Set<string> = new Set()) => {
    const selected = new Map<string, Map<string, JsonObject>>()
    const queue = [...roots]
    const visit = (value: JsonValue) => {
      if (Array.isArray(value)) {
        for (const v of value) visit(v)
        return
      }
      if (value === null || typeof value !== "object") return
      for (const [field, item] of Object.entries(value)) {
        const target = field.endsWith("_unit_id")
          ? "text_unit"
          : field === "translation_id"
            ? "translation"
            : field === "annotation_set_id"
              ? "annotation_set"
              : undefined
        if (
          target &&
          typeof item === "string" &&
          !(target === "translation" && external.has(item))
        ) {
          const rows = selected.get(target) ?? new Map<string, JsonObject>()
          if (!rows.has(item)) {
            const row = dictionary.get(target)?.get(item)
            if (!row) throw new Error("fixture dictionary reference")
            rows.set(item, row)
            selected.set(target, rows)
            queue.push(row)
          }
        }
        visit(item)
      }
    }
    while (queue.length) {
      const row = queue.pop()
      if (row) visit(row)
    }
    return selected
  }
  const localize = (
    fragments: Fragment[],
    external: Set<string> = new Set(),
    supplied: Set<string> = new Set(),
  ) => {
    const sample = fragments[0]
    if (!sample) return
    const selected = dictionaryClosure(
      fragments.flatMap((f) => f.rows),
      external,
    )
    for (const [table, values] of selected) {
      const { baseKey: _baseKey, ...dictionaryScope } = sample
      added.push({
        ...dictionaryScope,
        table,
        owner: GLOBAL,
        partition: sample.purpose === "catalog" ? "bootstrap" : "detail",
        segment:
          sample.purpose === "catalog"
            ? (sample.segment ?? "shared")
            : `${decodeURIComponent(fileKeyFor(sample).split("/")[2] ?? "shared")}:band-${fileKeyFor(sample).split("/")[3] ?? "0"}`,
        rows: sortRows(
          [...values.values()].filter(
            (row) => !supplied.has(canonicalText([table, row["id"] ?? null])),
          ),
          primaryKey(table),
        ),
      })
    }
  }
  const externalByFile = new Map<string, Set<string>>()
  for (const [key, fragments] of groupsByFile) {
    const external = new Set<string>()
    for (const selection of fragments.flatMap((f) => f.rows.flatMap(selections))) {
      const sample = sharedScope(selection)
      if (!sample) continue
      const target = fileKeyFor(sample)
      const id = stringValue(selection["translation_id"])
      const translation = dictionary.get("translation")?.get(id)
      if (!translation) throw new Error("fixture shared translation")
      const group = shared.get(target) ?? { sample, rows: new Map<string, JsonObject>() }
      group.rows.set(id, translation)
      shared.set(target, group)
      external.add(id)
      const deps = sharedDependencies.get(key) ?? new Set<string>()
      deps.add(target)
      sharedDependencies.set(key, deps)
    }
    externalByFile.set(key, external)
  }
  for (const { sample, rows } of shared.values()) {
    const fragment = { ...sample, table: "translation", rows: [...rows.values()] }
    split.push(fragment)
    localize([fragment])
  }
  for (const [key, fragments] of groupsByFile) {
    const roots = [...(externalByFile.get(key) ?? [])].map((id) => {
      const row = dictionary.get("translation")?.get(id)
      if (!row) throw new Error("fixture selected translation")
      return row
    })
    const supplied = new Set(
      [...dictionaryClosure(roots)].flatMap(([table, rows]) =>
        [...rows.keys()].map((id) => canonicalText([table, id])),
      ),
    )
    localize(fragments, externalByFile.get(key), supplied)
  }
  return {
    sharedDependencies,
    fragments: [...split, ...added].sort(
      (a, b) =>
        compareCodePoints(a.table, b.table) ||
        compareCodePoints(a.owner.kind, b.owner.kind) ||
        compareCodePoints(a.owner.id ?? "", b.owner.id ?? "") ||
        compareCodePoints(a.partition, b.partition) ||
        compareCodePoints(a.segment ?? "", b.segment ?? ""),
    ),
  }
}

function sourceReferences(
  fragments: readonly Fragment[],
  files: readonly JsonObject[],
): Map<string, JsonObject[]> {
  const contexts = new Map<string, Set<string>>()
  for (const fragment of fragments)
    if (fragment.table === "face")
      for (const row of fragment.rows) {
        const identity = canonicalText([row["id"] ?? null, fragment.region ?? null])
        const keys = contexts.get(identity) ?? new Set<string>()
        keys.add(fileKeyFor(fragment))
        contexts.set(identity, keys)
      }
  const locations = new Map<string, Set<string>>()
  for (const fragment of fragments) {
    const source = fragment.baseKey
      ? fragments.find(
          (f) =>
            fileKeyFor(f) === fragment.baseKey &&
            f.table === fragment.table &&
            f.segment === fragment.baseSegment,
        )
      : fragment
    if (!source) throw new Error("fixture source base")
    for (const row of source.rows) {
      const owners: { owner: JsonObject; face?: JsonValue }[] =
        fragment.table === "printing"
          ? (row["faces"] as JsonObject[]).map((face) => ({
              owner: {
                kind: "printing_face",
                id: row["id"] ?? null,
                face_id: face["face_id"] ?? null,
              },
              face: face["face_id"] ?? null,
            }))
          : fragment.table === "vocabulary"
            ? [
                {
                  owner: {
                    kind: "vocabulary",
                    vocabulary_kind: row["kind"] ?? null,
                    code: row["code"] ?? null,
                  },
                },
              ]
            : [
                  "face_revision",
                  "product",
                  "product_family",
                  "keyword",
                  "qa_version",
                  "cr_clause",
                ].includes(fragment.table)
              ? [
                  {
                    owner: { kind: fragment.table, id: row["id"] ?? null },
                    ...(fragment.table === "face_revision" ? { face: row["face_id"] ?? null } : {}),
                  },
                ]
              : []
      for (const { owner, face } of owners) {
        const identity = canonicalText(owner)
        const keys = locations.get(identity) ?? new Set<string>()
        keys.add(fileKeyFor(fragment))
        if (face !== undefined)
          for (const key of contexts.get(canonicalText([face, fragment.region ?? null])) ?? [])
            keys.add(key)
        locations.set(identity, keys)
      }
    }
  }
  const pointers = (value: JsonValue): JsonObject[] => {
    if (Array.isArray(value)) return value.flatMap(pointers)
    if (value === null || typeof value !== "object") return []
    return [
      ...["source", "counterpart"].flatMap((field) =>
        typeof value[field] === "object" && value[field] !== null
          ? [objectValue(value[field])]
          : [],
      ),
      ...Object.values(value).flatMap(pointers),
    ]
  }
  const refs = new Map(
    files.map((file) => [
      stringValue(file["key"]),
      { key: file["key"] ?? null, sha256: file["sha256"] ?? null },
    ]),
  )
  const targets = new Map<string, Set<string>>()
  for (const fragment of fragments) {
    const key = fileKeyFor(fragment)
    const selected = targets.get(key) ?? new Set<string>()
    for (const pointer of fragment.rows.flatMap(pointers)) {
      const source = locations.get(canonicalText(pointer["owner"] ?? null))
      if (!source) throw new Error("fixture source owner")
      for (const key of source) selected.add(key)
    }
    targets.set(key, selected)
  }
  return new Map(
    [...targets].map(([key, targets]) => [
      key,
      [...targets].sort(compareCodePoints).map((key) => {
        const ref = refs.get(key)
        if (!ref) throw new Error("fixture source file")
        return ref
      }),
    ]),
  )
}

function blob(value: JsonValue): { bytes: Uint8Array; hash: string; path: string } {
  const bytes = canonical(value)
  const hash = digest(bytes)
  return { bytes, hash, path: `snapshots/blobs/${hash.slice(7)}.json` }
}

function regionalLocations(fragments: readonly Fragment[], region: string): JsonObject {
  const cards = new Map<string, string>()
  const printings = new Map<string, [string, number, number, string][]>()
  const states = ["official", "provisional", "none"]
  for (const fragment of fragments) {
    if (fragment.region !== region || fragment.partition !== "bootstrap") continue
    const key = fileKeyFor(fragment)
    if (fragment.table === "card") {
      for (const row of fragment.rows) cards.set(stringValue(row["id"]), key)
    }
    if (fragment.table === "printing") {
      for (const row of fragment.rows) {
        const id = stringValue(row["card_id"])
        const rows = printings.get(id) ?? []
        rows.push([
          stringValue(row["card_no"]),
          integerValue(row["int_id"]),
          states.indexOf(stringValue(row["card_no_state"])),
          key,
        ])
        printings.set(id, rows)
      }
    }
  }
  const keys = [
    ...new Set([
      ...cards.values(),
      ...[...printings.values()].flatMap((rows) => rows.map((row) => row[3])),
    ]),
  ].sort(compareCodePoints)
  const positions = new Map(keys.map((key, index) => [key, index]))
  return {
    format_version: FORMAT,
    region,
    file_keys: keys,
    cards: [...cards.keys()]
      .sort(compareCodePoints)
      .map((id) => [
        id,
        positions.get(cards.get(id) ?? "") ?? null,
        (printings.get(id) ?? [])
          .sort((a, b) => a[1] - b[1])
          .map(([number, intId, state, key]) => [number, intId, state, positions.get(key) ?? null]),
      ]),
  }
}

export async function buildSnapshot(options: BuildOptions): Promise<BuiltSnapshot> {
  const cards = options.cards ?? CARDS
  const profiles = [
    ...new Set([PROFILE.region, ...cards.map((card) => card.ban?.region ?? PROFILE.region)]),
  ].map(standardProfile)
  const dataVersion = options.dataVersion ?? "20260929T000000Z-0001"
  const publishedAt = options.publishedAt ?? "2026-09-29T00:00:00Z"
  const families = SETS
  const vocabulary = SYNTHETIC_VOCABULARY
  const builder = new Builder()
  const images = new Map<string, Uint8Array>()
  const artistIds = new Map<string, string>()

  for (const [code, text] of Object.entries(vocabulary.classes))
    addVocabulary(builder, "class", code, text)
  for (const [code, text] of Object.entries(vocabulary.types))
    addVocabulary(builder, "type", code, text)
  for (const [code, text] of Object.entries(vocabulary.rarities))
    addVocabulary(builder, "rarity", code, text)
  for (const [code, text] of Object.entries(vocabulary.traits))
    addVocabulary(builder, "trait", code, text)
  const titles = new Set(cards.flatMap((card) => card.faces.flatMap((face) => face.titles ?? [])))
  for (const title of titles) addVocabulary(builder, "title", title, { ja: title })
  addVocabulary(builder, "frame", "normal", { ja: "通常", zhHant: "一般", en: "Standard" })
  addVocabulary(builder, "frame", "alt", { ja: "特別", zhHant: "特別", en: "Special" })
  addSets(builder, families)
  addStamp(builder)
  addKeywords(builder)
  for (const profile of profiles) addRules(builder, profile)
  for (const [seed, card] of cards.entries()) {
    await addCard({
      builder,
      card,
      owner: home(card.set),
      encodeImage: options.encodeImage,
      images,
      seed,
      vocabulary,
      artistIds,
    })
  }
  builder.push("card_route_alias", GLOBAL, "detail", {
    namespace: "official",
    old_key: "BP01-002A",
    target_namespace: "official",
    target_key: "BP01-002a",
    reason: "renumbered",
  })
  builder.push("route_override", GLOBAL, "detail", {
    route_key: "BP01-002",
    printing_id: "p:bp01-002",
  })
  const usedArtists = new Set(
    fragmentsOf(builder, "art").flatMap((row) =>
      (row["artists"] as JsonObject[]).map((item) => stringValue(item["artist_id"])),
    ),
  )
  for (const id of ARTISTS)
    if (usedArtists.has(id))
      builder.push("artist", GLOBAL, "detail", { id, display_name: id.slice(7) })
  for (const [name, id] of artistIds)
    builder.push("artist", GLOBAL, "detail", { id, display_name: name })

  // Text units and chosen translations land in the bootstrap or the detail partition (format §3.1).
  for (const [id, unit] of builder.units) {
    builder.push("text_unit", GLOBAL, unit.bootstrap ? "bootstrap" : "detail", {
      id,
      lang: unit.lang,
      text: unit.text,
    })
  }
  for (const row of builder.translationRows.values()) {
    const { bootstrap, ...rest } = row
    builder.push("translation", GLOBAL, bootstrap === true ? "bootstrap" : "detail", rest)
  }

  const { fragments, sharedDependencies } = familyFragments(builder.fragments.values())

  const locatorRows = new Map<string, { family: string; rows: JsonValue[] }>()
  for (const fragment of fragments)
    if (fragment.purpose === "print" && fragment.table === "printing") {
      const key = `catalog/${fragment.region ?? "shared"}/family-${encodeURIComponent(fragment.owner.id ?? "")}/0`
      const entry = locatorRows.get(key) ?? { family: fragment.owner.id ?? "", rows: [] }
      entry.rows.push(
        ...fragment.rows.map((r) => [r["id"] ?? null, r["card_id"] ?? null, r["card_no"] ?? null]),
      )
      locatorRows.set(key, entry)
    }
  const specs = new Map<string, FileSpec>()
  for (const fragment of fragments) {
    const key = fileKeyFor(fragment)
    const role = key.startsWith("images/")
      ? "images"
      : key.startsWith("catalog/")
        ? "bootstrap"
        : "text"
    const spec = specs.get(key) ?? { key, role, fragments: [], dependencies: [] }
    spec.fragments.push(fragment)
    specs.set(key, spec)
  }

  for (const key of locatorRows.keys())
    if (!specs.has(key)) specs.set(key, { key, role: "bootstrap", fragments: [], dependencies: [] })
  const config: JsonObject = {
    format_version: FORMAT,
    languages: [
      { code: "en", fallback_order: ["ja"], display_name: "English" },
      { code: "ja", fallback_order: [], display_name: "日本語" },
      { code: "zh-Hant", fallback_order: ["ja"], display_name: "繁體中文" },
    ].filter((language) => [...builder.units.values()].some((unit) => unit.lang === language.code)),
    digital_endpoints: [
      {
        game: "sv1",
        card_url_template: "https://example.invalid/sv1/{official_id}/{provider_lang}",
        language_map: { ja: "ja" },
        status: "unknown",
        refresh_policy: "frozen",
      },
      {
        game: "svwb",
        card_url_template: "https://example.invalid/svwb/{official_id}/{provider_lang}",
        language_map: { ja: "ja" },
        status: "unknown",
        refresh_policy: "on_sve_release",
      },
    ],
    shop_links: [],
    image_sizes: IMAGE_SIZES.map((size) => ({ ...size })),
    search: { grammar_version: "synthetic-v1", normalizer_version: "synthetic-v1" },
    catalog_feedback_url: "https://example.invalid/feedback",
    third_party_image_policy: "mirror_reviewed",
    deck_eligibility_policy: "regional_decklog",
  }
  const programs: JsonObject = { format_version: FORMAT, entries: [] }

  const files = new Map<string, Uint8Array>()
  const fileRows: JsonObject[] = []
  const register = (
    key: string,
    role: string,
    value: JsonValue,
    rowCounts: JsonValue[],
    dependencies: JsonObject[],
  ): JsonObject => {
    const { bytes, hash, path } = blob(value)
    files.set(path, bytes)
    const row: JsonObject = {
      path,
      sha256: hash,
      bytes: bytes.length,
      compressed_bytes: { br: null },
      key,
      role,
      purpose: role === "config" || role === "programs" ? role : (key.split("/")[0] ?? null),
      region:
        key.split("/")[1] === "shared" || !key.includes("/") ? null : (key.split("/")[1] ?? null),
      segment:
        !key.includes("/") || key.startsWith("card-location/")
          ? "shared"
          : key.split("/")[0] === "catalog"
            ? decodeURIComponent(key.split("/")[2] ?? "shared")
            : `${decodeURIComponent(key.split("/")[2] ?? "shared")}:band-${key.split("/")[3] ?? "0"}`,
      row_counts: rowCounts,
      dependencies,
      source_refs: [],
    }
    fileRows.push(row)
    return { key, sha256: hash }
  }
  const counts = (container: JsonObject): JsonValue[] =>
    Object.entries(objectValue(container["tables"])).flatMap(([table, list]) =>
      (list as JsonValue[][]).map((f) => [
        table,
        (f[0] as JsonValue[])[0] ?? null,
        (f[0] as JsonValue[])[1] ?? null,
        f[1] ?? null,
        f[2] ?? null,
        (f[4] as JsonValue[]).length,
      ]),
    )
  const configRef = register("config", "config", config, [], [])
  register("programs", "programs", programs, [], [])
  const bootstrapRefs = new Map<string, JsonObject>()
  for (const key of [...specs.keys()].sort(
    (a, b) =>
      (a === "catalog/shared/shared/0" ? -2 : a.startsWith("translation/") ? -1 : 0) -
        (b === "catalog/shared/shared/0" ? -2 : b.startsWith("translation/") ? -1 : 0) ||
      compareCodePoints(a, b),
  )) {
    const spec = specs.get(key)
    if (
      !spec ||
      (spec.role !== "bootstrap" && !key.startsWith("print/") && !key.startsWith("translation/"))
    )
      continue
    const container = buildContainer(spec, bootstrapRefs)
    const locators = locatorRows.get(key)
    if (locators)
      container["card_locators"] = {
        [locators.family]: locators.rows.sort((a, b) =>
          compareCodePoints(stringValue((a as JsonValue[])[0]), stringValue((b as JsonValue[])[0])),
        ),
      }
    bootstrapRefs.set(
      key,
      register(
        key,
        spec.role,
        container,
        counts(container),
        [
          ...new Set([
            ...(sharedDependencies.get(key) ?? []),
            ...(key === "catalog/shared/shared/0" ? [] : ["catalog/shared/shared/0"]),
          ]),
        ]
          .sort(compareCodePoints)
          .map((target) => {
            const ref = bootstrapRefs.get(target)
            if (!ref) throw new Error("fixture translation dependency")
            return ref
          }),
      ),
    )
  }
  const anchors = new Map<string, string>()
  for (const [key, spec] of specs) {
    if (spec.role !== "bootstrap" && !key.startsWith("print/")) continue
    for (const fragment of spec.fragments)
      if (["printing", "face"].includes(fragment.table))
        for (const row of fragment.rows)
          anchors.set(`${fragment.table}\0${stringValue(row["id"])}`, key)
  }
  for (const key of [...specs.keys()].sort(compareCodePoints)) {
    const spec = specs.get(key)
    if (
      !spec ||
      spec.role === "bootstrap" ||
      key.startsWith("print/") ||
      key.startsWith("translation/")
    )
      continue
    const container = buildContainer(spec, bootstrapRefs)
    const dependencies = new Map<string, JsonObject>()
    if (spec.role === "images") dependencies.set("config", configRef)
    else {
      const common = bootstrapRefs.get("catalog/shared/shared/0")
      if (!common) throw new Error("fixture common catalog")
      dependencies.set("catalog/shared/shared/0", common)
    }
    for (const target of sharedDependencies.get(key) ?? []) {
      const ref = bootstrapRefs.get(target)
      if (!ref) throw new Error("fixture translation dependency")
      dependencies.set(target, ref)
    }
    for (const fragment of spec.fragments) {
      if (fragment.table === "printing_image")
        for (const row of fragment.rows) {
          for (const [table, field] of [
            ["printing", "printing_id"],
            ["face", "face_id"],
          ] as const) {
            const anchor = anchors.get(`${table}\0${stringValue(row[field])}`)
            const ref = bootstrapRefs.get(anchor ?? "")
            if (!anchor || !ref) throw new Error("missing media anchor")
            dependencies.set(anchor, ref)
          }
        }
      if (
        fragment.partition === "detail" &&
        ["printing", "face_revision"].includes(fragment.table)
      ) {
        const base = fragment.baseKey ?? ""
        const ref = bootstrapRefs.get(base)
        if (!ref) throw new Error("missing detail base")
        dependencies.set(base, ref)
      }
    }
    register(
      key,
      spec.role,
      container,
      counts(container),
      [...dependencies].sort(([a], [b]) => compareCodePoints(a, b)).map(([, ref]) => ref),
    )
  }
  const sources = sourceReferences(fragments, fileRows)
  for (const file of fileRows) file["source_refs"] = sources.get(stringValue(file["key"])) ?? []
  for (const [path, bytes] of images) files.set(path, bytes)

  const view = (table: string, partition?: Partition): JsonObject[] =>
    fragments
      .filter((f) => f.table === table && (partition === undefined || f.partition === partition))
      .flatMap((f) => f.rows)
  const keywordUniverse = sortRows(view("keyword"), ["id"]).map((row) => ({
    id: row["id"] ?? null,
    kind: row["kind"] ?? null,
    definition_unit_id: row["definition_unit_id"] ?? null,
    actions: row["actions"] ?? null,
  }))
  const qaCards = new Set<string>()
  const versions = new Map(view("qa_version").map((row) => [stringValue(row["id"]), row]))
  for (const row of view("qa"))
    for (const id of (versions.get(stringValue(row["current_version_id"]))?.["cards"] as
      string[] | undefined) ?? [])
      qaCards.add(id)
  const faceCards = new Map(
    view("face").map((row) => [stringValue(row["id"]), stringValue(row["card_id"])]),
  )
  const errataCards = new Map<string, Set<string>>()
  for (const row of view("errata")) {
    const region = stringValue(row["region"])
    const ids = errataCards.get(region) ?? new Set<string>()
    errataCards.set(region, ids)
    for (const version of row["versions"] as JsonObject[])
      for (const change of version["changes"] as JsonObject[])
        ids.add(faceCards.get(stringValue(change["face_id"])) ?? "")
  }

  const regions = [
    ...new Set(cards.flatMap((card) => card.printings.map((printing) => printing.region))),
  ].sort(compareCodePoints)
  for (const region of regions)
    register(`card-location/${region}`, "text", regionalLocations(fragments, region), [], [])
  fileRows.sort((a, b) => compareCodePoints(stringValue(a["key"]), stringValue(b["key"])))
  const languages = [...new Set([...builder.units.values()].map((unit) => unit.lang))].sort(
    compareCodePoints,
  )
  const manifest: JsonObject = {
    format_version: FORMAT,
    data_version: dataVersion,
    published_at: publishedAt,
    data_as_of: options.dataAsOf ?? AS_OF,
    regions,
    languages,
    required_capabilities: [
      "column-partition-v1",
      "digital-same-name-links-v1",
      "fragment-container-v1",
      "image-entity-buckets-v1",
      "image-id-url-v1",
      "jp-source-translation-v1",
      "public-annotation-v1",
      "rules-name-on-demand-v1",
    ],
    engine_support_target: {
      engine_version: null,
      engine_build_hash: null,
      validation_policy_id: null,
    },
    files: fileRows,
    config_ref: configRef,
    partitioning: { algorithm: "sha256-mod-v1", bucket_count: 64 },
    coverage: { reviews: [], translations: [], mechanics: [] },
    mechanic_universe_id: digest(canonical(keywordUniverse)),
    restriction_coverage: profiles.map((profile) => ({
      profile_id: profile.id,
      from_date: options.restrictionAsOf ?? profile.effectiveFrom,
      until_date: options.restrictionAsOf
        ? new Date(Date.parse(`${options.restrictionAsOf}T00:00:00Z`) + 86_400_000)
            .toISOString()
            .slice(0, 10)
        : null,
      state: options.restrictionCoverageState ?? "complete",
      source_url: "https://example.invalid/restrictions",
    })),
    source_windows: [
      {
        kind: "errata",
        region: "jp",
        scope_key: "region:*",
        from_date: "2026-01-01",
        until_date: null,
        as_of: options.dataAsOf ?? AS_OF,
        state: "complete",
        source_url: "https://example.invalid/errata",
      },
      {
        kind: "qa",
        region: "jp",
        scope_key: "region:*",
        from_date: "2026-01-01",
        until_date: null,
        as_of: options.dataAsOf ?? AS_OF,
        state: "complete",
        source_url: "https://example.invalid/qa",
      },
    ],
    qa_card_ids: [...qaCards].sort(compareCodePoints),
    errata_card_ids: Object.fromEntries(
      regions.map((region) => [
        region,
        [...(errataCards.get(region) ?? [])].sort(compareCodePoints),
      ]),
    ),
    changes_ref: null,
  }
  const manifestBytes = canonical(manifest)
  const manifestHash = digest(manifestBytes)
  const manifestPath = `snapshots/manifests/${manifestHash.slice(7)}.json`
  files.set(manifestPath, manifestBytes)
  for (const [path, bytes] of constructionIndexFiles(
    (table) => fragmentsOf(builder, table),
    manifest,
    manifestHash,
  ))
    files.set(path, bytes)

  const entry = {
    data_version: dataVersion,
    published_at: publishedAt,
    format_version: FORMAT,
    required_capabilities: [
      "column-partition-v1",
      "digital-same-name-links-v1",
      "fragment-container-v1",
      "image-entity-buckets-v1",
      "image-id-url-v1",
      "jp-source-translation-v1",
      "public-annotation-v1",
      "rules-name-on-demand-v1",
    ],
    manifest_path: manifestPath,
    manifest_sha256: manifestHash,
    engine_support_target: {
      engine_version: null,
      engine_build_hash: null,
      validation_policy_id: null,
    },
  }
  files.set(
    "snapshots/versions/index.json",
    canonical({ index_format: 2, revision: 2, current: entry, previous: null }),
  )

  const countsOut: Record<string, number> = {}
  for (const table of tables()) countsOut[table] = fragmentsOf(builder, table).length
  return { files, manifest, manifestPath, counts: countsOut }
}

export function canonicalSize(snapshot: BuiltSnapshot): number {
  let total = 0
  for (const bytes of snapshot.files.values()) total += bytes.length
  return total
}
