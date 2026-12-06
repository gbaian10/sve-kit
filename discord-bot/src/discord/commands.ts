// Only a global command can be offered to a user install. A guild command of the same name
// would show up next to it as a second entry.

/**
 * Every command carries the `sve-` prefix, so it stays apart from other bots' commands in the
 * same guild. This constant is the only place the card command's name is written.
 */
export const CARD_COMMAND_NAME = "sve-card"

/**
 * `/sve-card query:<text>` with autocomplete. Installable to a guild (0) and to a user (1);
 * usable in guilds (0), in the bot's own DM (1) and in other DMs and group DMs (2).
 */
export const CARD_COMMAND = {
  name: CARD_COMMAND_NAME,
  type: 1,
  description: "Look up a Shadowverse: Evolve card by name or card number",
  description_localizations: {
    "zh-TW": "用卡名或卡號查 Shadowverse: Evolve 的卡片",
    ja: "カード名またはカード番号で Shadowverse: Evolve のカードを検索",
  },
  options: [
    {
      type: 3,
      name: "query",
      description: "Card name, card number, or part of either",
      description_localizations: {
        "zh-TW": "卡名、卡號，或其中一部分",
        ja: "カード名・カード番号、またはその一部",
      },
      required: true,
      autocomplete: true,
    },
  ],
  integration_types: [0, 1],
  contexts: [0, 1, 2],
} as const

export const PRICE_COMMAND_NAME = "sve-price"

/**
 * `/sve-price query:<text>` with the card command's autocomplete: offered wherever the card
 * command is, so that an allowed user's own install has it in any server. Who is answered,
 * suggestions included, is decided per interaction, not here.
 */
const PRICE_COMMAND = {
  name: PRICE_COMMAND_NAME,
  type: 1,
  description: "Look up private card prices",
  description_localizations: {
    "zh-TW": "私下查詢卡片價格",
    ja: "カード価格を非公開で検索",
  },
  options: [{ ...CARD_COMMAND.options[0], max_length: 256 }],
  integration_types: CARD_COMMAND.integration_types,
  contexts: CARD_COMMAND.contexts,
} as const

/**
 * The whole command set, all of it global. Registration sends it in one bulk overwrite, so a
 * command that is renamed or removed here disappears everywhere.
 */
export const COMMANDS = [CARD_COMMAND, PRICE_COMMAND] as const
