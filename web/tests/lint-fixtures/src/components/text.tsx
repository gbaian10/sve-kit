import { useTranslation } from "react-i18next"

// case: translated text and attributes -> none
export const Translated = () => {
  const { t } = useTranslation()
  return (
    <button type="button" aria-label={t("close")} title={t("close")} data-testid="close">
      {t("close")} 3/5
    </button>
  )
}

// case: literal JSX text -> no-restricted-syntax
export const LiteralText = () => <p>Hello world</p>

// case: full-width punctuation is copy, ASCII and symbols are not -> no-restricted-syntax
export const Separators = ({ on }: { readonly on: boolean }) => <p>1 / 2 × {on ? "・" : "-"}</p>

// case: literal string in a JSX expression -> no-restricted-syntax
export const LiteralExpression = ({ on }: { readonly on: boolean }) => <p>{on ? "Enabled" : ""}</p>

// case: literal aria-label -> no-restricted-syntax
export const LiteralAriaLabel = () => <button type="button" aria-label="Close" />

// case: literal placeholder and aria-label -> no-restricted-syntax, no-restricted-syntax
export const LiteralPlaceholder = () => <input aria-label="Search" placeholder="Search cards" />

// case: literal alt -> no-restricted-syntax
export const LiteralAlt = () => <img src="/a.png" alt="Card art" />

// case: translated keys and non-copy props -> none
export const Dynamic = ({ on }: { readonly on: boolean }) => {
  const { t } = useTranslation()
  return (
    <span title={t(on ? "on" : "off")} data-state="ready">
      {t("open")}
    </span>
  )
}

// case: an attribute expression can contain copy -> no-restricted-syntax
export const ExpressionTitle = ({ on }: { readonly on: boolean }) => (
  <span title={on ? "Enabled" : ""} />
)

// case: only CardImage has a typed alt mode -> no-restricted-syntax
export const NativeAlt = () => <img src="/a.png" alt="decorative" />

declare function CardImage(props: { alt: "decorative" | "identify" }): React.JSX.Element
declare function copyIcon(format: "text" | "code"): React.JSX.Element

// case: an image mode and icon format are not copy -> none
export const Modes = () => (
  <>
    <CardImage alt="decorative" />
    {copyIcon("text")}
  </>
)

// case: literal template in a child and in a title -> no-restricted-syntax, no-restricted-syntax
export const Count = ({ n }: { readonly n: string }) => (
  <span title={`Cards: ${n}`}>{`${n} 枚`}</span>
)

// case: templates picked by a condition -> no-restricted-syntax, no-restricted-syntax
export const Picked = ({ n }: { readonly n: string }) => (
  <span title={n ? `Cards: ${n}` : ""}>{n !== "" && `${n} 枚`}</span>
)

// case: an all-caps unit and a class template are not copy -> none
export const Unit = ({ n }: { readonly n: string }) => (
  <span className={n ? `count-${n}` : ""}>{n ? `${n} PP` : null}</span>
)

// case: CJK punctuation in a direct template -> no-restricted-syntax
export const Divider = ({ n }: { readonly n: string }) => <span>{`・${n}`}</span>

// case: accessible value text is copy -> no-restricted-syntax
export const Level = () => <progress value={1} aria-valuetext="Done" />

// case: role descriptions are copy -> no-restricted-syntax
export const Region = () => <div role="group" aria-roledescription="Deck" />

// case: an aria placeholder is copy -> no-restricted-syntax
export const Hint = () => <input aria-placeholder="Enter a name" />

// case: nested translation keys and ratios are not copy -> none
export const Ratio = ({ n }: { readonly n: string }) => {
  const { t } = useTranslation()
  return <span title={t(`count.${n}`)}>{`${n}/10`}</span>
}
