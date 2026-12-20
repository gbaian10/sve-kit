// case: dangerouslySetInnerHTML -> no-restricted-syntax
export const Html = ({ html }: { readonly html: string }) => (
  <div dangerouslySetInnerHTML={{ __html: html }} />
)

// case: image without alt -> jsx-a11y/alt-text
export const NoAlt = () => <img src="/a.png" />

declare function CardImage(props: { src: string; alt?: string }): React.JSX.Element

// case: CardImage is checked as an img -> jsx-a11y/alt-text
export const CardNoAlt = () => <CardImage src="/a.png" />

// case: mouse-only click on a div -> jsx-a11y/click-events-have-key-events, jsx-a11y/no-static-element-interactions
export const MouseOnly = ({ onPick }: { readonly onPick: () => void }) => <div onClick={onPick} />

// case: a focusable control must stay in the accessibility tree -> jsx-a11y/no-aria-hidden-on-focusable
export const Hidden = () => (
  <button type="button" aria-hidden="true">
    1
  </button>
)

// case: an empty control has no accessible name -> jsx-a11y/control-has-associated-label
export const Unnamed = () => <button type="button" />

// case: a native button must choose its form behaviour -> react/button-has-type
export const ImplicitSubmit = () => <button>1</button>

// case: an explicitly named submit button -> none
export const Submit = ({ name }: { readonly name: string }) => <button type="submit">{name}</button>
