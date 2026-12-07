import { ArrowLeft } from "lucide-react"
import { useEffect, useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"

import type { HostMessage } from "../../battle/contract"
import { BATTLE_CDN } from "../../battle/engine/assets"
import { startLocalBattle } from "../../battle/engine/client"
import type { BattleBuild } from "../../battle/engine/protocol"
import type { BattleSource } from "../../battle/source"
import { catalogOf, createSnapshotClient, stringValue } from "../../data"
import { BattleScreen } from "./BattleScreen"

export function PracticeMatch({ build }: { readonly build: BattleBuild }) {
  const { t } = useTranslation()
  const [source, setSource] = useState<BattleSource>()
  const [opened, setOpened] = useState(false)
  const [failed, setFailed] = useState(false)
  const [catalogue, setCatalogue] = useState<"loading" | "ready" | "unsupported">("loading")
  const client = useMemo(
    () =>
      createSnapshotClient(BATTLE_CDN, { region: build.region, pinnedManifest: build.manifest }),
    [build.manifest, build.region],
  )

  useEffect(() => {
    let mounted = true
    const loadCatalogue = async () => {
      await client.load()
      if (client.status().state !== "ready") throw new Error("match manifest is unavailable")
      await client.prefetchPrintings?.()
      const snapshot = client.snapshot()
      if (snapshot?.manifestHash !== build.manifest || snapshot.printingReady !== true) {
        throw new Error("match printing catalogue is incomplete")
      }
      if (!mounted) return
      const { index } = catalogOf(snapshot)
      const printingIds = new Set([
        build.leaders.p1.printing_id,
        build.leaders.p2.printing_id,
        ...build.options.decks.flatMap(({ main, evolve }) => [...main, ...evolve]),
      ])
      for (const id of printingIds) {
        const printing = index.printing(id)
        const card = printing && index.card(stringValue(printing["card_id"]))
        if (card?.["engine_supported"] === false) {
          setCatalogue("unsupported")
          return
        }
        if (card?.["engine_supported"] !== true) throw new Error("match card is unavailable")
      }
      setCatalogue("ready")
    }
    void loadCatalogue().catch(() => {
      if (mounted) setFailed(true)
    })
    return () => {
      mounted = false
    }
  }, [build, client])

  useEffect(() => {
    if (catalogue !== "ready") return
    // The first question is prepared while the match is in the lobby. Nothing answers it
    // until the player enters. The Worker answers the opponent seat, which has no main-thread port.
    const battle = startLocalBattle(build.options)
    const channel = battle.channels.p1
    if (!channel) {
      battle.terminate()
      throw new Error("practice match needs a player seat")
    }
    const listeners = new Set<(message: HostMessage) => void>()
    const history: HostMessage[] = []
    const source: BattleSource = {
      seat: channel.seat,
      submit: (command) => channel.submit(command),
      listen(listener) {
        history.forEach(listener)
        listeners.add(listener)
        return () => listeners.delete(listener)
      },
      close() {
        battle.terminate()
      },
    }
    const unsubscribe = channel.listen((incoming) => {
      // The opponent's thinking hint is not part of the battle contract's messages.
      if (incoming.kind === "baseline_start" || incoming.kind === "opponent") return
      const message: HostMessage =
        incoming.kind === "load_error"
          ? { kind: "host_error", format: 1, reason: "projection" }
          : incoming
      history.push(message)
      listeners.forEach((listener) => {
        listener(message)
      })
      if (
        message.kind === "host_error" ||
        (message.kind === "update" && message.input.kind === "engine_fault")
      ) {
        setFailed(true)
      }
      if (message.kind === "update" && message.input.kind === "question") setSource(source)
    })
    return () => {
      unsubscribe()
      source.close()
    }
  }, [build, catalogue])

  const ready = source !== undefined && catalogue === "ready" && !failed
  const leave = (
    <Link to="/" className="bp-chip-link">
      <ArrowLeft aria-hidden="true" className="bp-chip-icon" />
      {t("play.leave")}
    </Link>
  )
  return (
    <main>
      <h1 className="sr-only">{t("play.title")}</h1>
      {opened && source !== undefined ? (
        <BattleScreen
          source={source}
          leaders={build.leaders}
          client={client}
          corner={leave}
          practice
        />
      ) : (
        <div className="bp-root">
          <section className="bp-notice content-center justify-items-center gap-3">
            <button
              type="button"
              className="bp-chip-link"
              disabled={!ready}
              onClick={() => {
                setOpened(true)
              }}
            >
              {t("play.practice.start")}
            </button>
            {catalogue === "unsupported" ? (
              <span role="alert">{t("play.practice.engineUnsupported")}</span>
            ) : failed ? (
              <span role="alert">{t("play.stopped")}</span>
            ) : !ready ? (
              <span role="status">{t("play.loading")}</span>
            ) : null}
            <div className="flex gap-3">
              {leave}
              <Link to="/play?scene=preset" className="bp-chip-link">
                {t("play.practice.fixtures")}
              </Link>
            </div>
          </section>
        </div>
      )}
    </main>
  )
}
