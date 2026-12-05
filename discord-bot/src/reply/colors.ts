import type { DesignClass } from "../../../web/src/domain/classes"

/**
 * The colour along a reply's box: the site's class colours (`web/src/styles/tokens.css`, dark
 * theme, which is the brighter set and reads on both Discord themes). A test keeps them equal
 * to that file.
 */
export const CLASS_COLOR: Record<DesignClass, number> = {
  forest: 0x7fbf5a,
  sword: 0xd6bb3e,
  rune: 0x8f97dc,
  dragon: 0xe38b3d,
  abyss: 0xe4668f,
  haven: 0xcdbb9c,
  neutral: 0xa3a7ae,
}
