# discord-bot

Discord card lookup bot (draft). It reads the same versioned snapshot as the web client and keeps
no card data of its own.

The core is plain functions with no Discord library:

| Module            | Role                                                                               |
| ----------------- | ---------------------------------------------------------------------------------- |
| `src/parse.ts`    | `[[…]]` references in a chat message                                               |
| `src/data/`       | Export-root fetcher, sha256 disk cache, both regions loaded through web's client   |
| `src/search/`     | JP and EN catalogs merged by card id; query rules (number, name, partial, similar) |
| `src/reply/`      | Card view, Discord message JSON, `custom_id` codec, card-text markers as icons     |
| `src/respond.ts`  | Text in, card replies out                                                          |
| `src/price/`      | The price preview: reading the quotes, its layout and controls, text in to reply   |
| `src/env-file.ts` | `KEY=value` files: the settings and the credential of the price source             |
| `src/cli.ts`      | Prints the replies for a query without connecting to Discord                       |

A query is answered by the first of four layers that finds anything: a card number, a whole
name, a partial match (number prefix, then names that start with the text, then names that
contain it), and last names that are a few characters off. The last layer compares the text
with the whole name and with each part of it (`nameParts` in `search/fuzzy.ts`): the character
after a title (稱號‧名字, 称号・名前), the phrases and words of an English name. Players
remember the character, seldom the title, and many cards share one. How long the text must be
before a wrong character is tolerated depends on what it is written with (three kanji, four
kana, five Latin letters), measured on the card names so that short input does not bring in
unrelated cards.

Matching, snapshot decoding and marker parsing are web's modules, imported by path from
`../web/src` (never through `web/src/data/index.ts`, which pulls in browser-only modules).
That is also why `tsconfig.json` lists the DOM library, Vite's client types and web's `env.d.ts`:
web's data layer is typed against browser globals, and its type-only imports reach modules that
read `import.meta.env`.

## Discord adapter

`src/discord/` connects the core to Discord over the Gateway with discord.js: the most widely
used library, it covers Gateway sessions, reconnects, rate limits, interactions and attachment
uploads, and it sends the API-shaped JSON the core writes without conversion. The version is
pinned in `bun.lock`.

| Module              | Role                                                                                    |
| ------------------- | --------------------------------------------------------------------------------------- |
| `config.ts`         | Settings file outside the repository; guild, channel and user allow lists               |
| `commands.ts`       | Slash command definitions for card lookup and the price preview                         |
| `handlers.ts`       | `[[…]]` in messages, `/sve-card` with autocomplete, buttons and selects, leaving guilds |
| `price-handlers.ts` | Price lookup, autocomplete, access checks and private preview controls                  |
| `log.ts`            | One JSON line per handled event                                                         |
| `main.ts`           | Client, intents (Guilds, Guild Messages, Message Content) and the `register` command    |
| `emoji-sync.ts`     | Uploads the icons as application emojis                                                 |

`/sve-card` and `/sve-price` are global commands, installable to a guild and to a user and
usable in guilds, DMs and group DMs. Who is answered is decided per interaction. For a card:

- In a guild listed in the settings, everyone. `[[…]]` in messages is answered only there, and
  the bot leaves any other guild it is added to.
- Anywhere else, only when the interaction comes through the app install of a user listed in
  `ALLOWED_USER_IDS`. Everyone else gets a private "not open for use" answer.

Who sees a reply:

| Reply                                         | Seen by         |
| --------------------------------------------- | --------------- |
| `[[…]]` in a message                          | everyone        |
| `/sve-card` through the guild's install       | everyone        |
| `/sve-card` through a user's own install only | everyone        |
| `/sve-price`                                  | the caller only |

For card replies through the install of a listed guild, `SITE_URL` enables the site link, and
a configured quote source enables the price button. Replies through a user install alone (in
another server, a DM, or a listed guild without the bot) hide both buttons and the candidates'
site link. Redraws and private copies apply the same rule using the control interaction's
installation authorization from Discord.

`/sve-price` shows private data, always to the caller alone. In a listed guild it answers every
member, through that guild's install. Anywhere else (another server, a DM, a listed guild the
bot is not installed in) it answers the users listed in `ALLOWED_USER_IDS` alone, through their
own install; someone else's install is not enough. Every control on a preview is checked the
same way, whatever its id says, and only on the preview of the person pressing it. Anyone else
gets the private "not open for use" answer before any quotes are read. `/sve-price` takes one
query and offers the same autocomplete suggestions as `/sve-card`. Picking a suggestion looks up
that printing. Users without price access receive an empty suggestion list. Its answer is one
Discord Components V2 container with the card image, the quotes and the menu of printings. The
row below can link to the card's page on the configured site, open the card, change the image size
(large across the box or small beside the name), and hide the controls. The preview's redraw
controls carry the printing, quote order and image size so each changes only the requested part
of the same private reply.

Pressing "View prices" opens the `/sve-price` preview for the card's current printing and face
in a new reply visible only to the person who pressed it. The bot checks that person's
`/sve-price` access before reading quotes. It sends a private "not open for use" message when
access is denied. The person who opens the preview can use its controls.

Pressing "View card" on a preview answers with the `/sve-card` reply for the printing and face the
preview shows, in a new reply visible only to the person who pressed it. The button uses the
preview's access and ownership checks. The card's site link and "View prices" button follow
the installation rules above, and its controls redraw that private card. Its "View prices"
button opens another private preview.

Each quote is a line of shop (a link to the item's page), condition, price and stock, with the
time it was checked in small text under it. Discord text has no colours, so the quotes are told
apart by emojis: the condition is a coloured badge (green A to red D, grey for unknown, purple
for graded), the stock a mark (🟢 in stock, 🔴 sold out, ⚪ price pending), and only a price that
can be bought is bold; a quote without a price has `￥—` in its place, so every line has the same
four parts. Every quote that fits Discord's 4,000 characters over all texts is listed, the
lowest price first in line for the room, and the rest is left to the card page.

A preview opens with the cheapest way to buy first: condition A in stock by price, then the
other conditions in stock (best condition first; however cheap, a worse card is not the same
offer), then in stock without a price yet, then sold out. The button after the last quote lists
them shop by shop instead, each shop's by condition and price, the shops in the order
`PRICE_SHOP_ORDER` gives and the rest as the price data has them; pressed again it goes back.
Like the image size and hiding the controls, it draws from the quotes the preview already holds,
without reading them again for five minutes after the preview loads them. After that a press
reads them anew. Other kinds of item (sealed and the like) follow under their own heading, ordered
the same way. Between the groups, tiers or shops, is a small separator; where the separators would
take the message past Discord's 40 components, the gap is a small empty line inside one text
instead.

The quotes are read from the site `PRICE_ORIGIN` names, which keeps them behind Cloudflare
Access, with the service token in the file `PRICE_ACCESS_FILE` names. Neither is written in this
repository; without the two settings the command stays registered and answers the users it
would show prices to with "not set up", and `check` and the `ready` line say `"prices": 0`.
A preview stays up as it was drawn. The small line under the lowest price says when the site
last gave or confirmed the index its quotes were drawn from, as a Discord timestamp (`<t:…:R>`),
so every reader sees how long ago that was, in their own language, and the figure keeps
counting. Each quote still carries the time its shop confirmed it, in Japan's time, and the mark
for one that is past its shop's window.
`bun run try -- --price …` draws the same preview with made-up quotes (`src/price/sample.ts`).

The price reader shares an in-memory cache across lookups. The gateway primes the index at startup
and requests it again before `PRICE_INDEX_TTL_SECONDS` (60 by default) elapse since its last
confirmation. The site can confirm that the index is unchanged using its ETag without sending a body.
The first lookup for a family fetches the shops and that family's latest quotes. Shops and latest
quotes are named by their content and kept without a time limit, up to `PRICE_CACHE_MIB`
(64 MiB by default, measured before JSON parsing) and 256 files. When either limit is exceeded,
the least recently used files go first. The reader evicts files a new index no longer names
and skips caching any file over half the byte budget. Lookups waiting for the same file share
one request. A failed read is retried on the next lookup. After a failed background refresh, the
gateway retries in the background after one TTL. If the index has expired, lookups wait for a
successful revalidation or fail.

Both settings accept one to six decimal digits. An index TTL of zero disables background refresh
and revalidates on every source lookup. A file budget of zero disables the reader's shops and
latest-quote cache.
The limits and index TTL apply to the shared reader. The five-minute preview retention
described above still applies to a button that reorders quotes already shown.
The lookup log records how each file arrived (`price_<stage>_fetched`, `_revalidated`,
`_cached` or `_joined`). The `price-cache` log records file and byte totals every 100 source
lookups, on eviction and when a file is too large to cache.

A command comes "through the guild's install" when it is used in a guild whose install Discord
names in the interaction's `authorizing_integration_owners`. An authorized guild install also
answers `[[…]]` in its channels. When the person who asked changes the card, the reply keeps
its visibility. Other readers get a private copy when they change the card on a public reply.

### Layout

A card reply is a Components V2 message (`IS_COMPONENTS_V2`): it has no content and no embed,
and everything it shows is a component. One container in the card's class colour holds, from
the top:

1. The name as a heading, with the class icon before it; under a translated name the printed
   name follows in small print.
2. The card image, large (a media gallery).
3. The type line in bold (class, card type, traits) and the cost, attack and defense.
4. A rule, then the card text. The parts the snapshot stores it in (the effect, then each
   section such as a token's definition) are separate texts with a rule between them, as on
   the site.
5. Small print: card number, rarity, region, data version, and where a translation comes from.
6. A rule, then the rows of controls about the card (below).

The row below the container can offer the site link, "View prices", the image-size button and
"Hide controls".

A query that finds one card opens it with the large image, for `[[…]]` and for `/sve-card`, in
the language its name was typed in: Japanese and Traditional Chinese on the JP printing, English
on the EN one, with the other languages a button away. A card number says nothing of the
language its reader wants, so it opens the printing it names: a JP number in Japanese, an EN
number in English. A name spelled the same in two languages does not tell which was typed, so
the reader's language does: the user's Discord language for `/sve-card`, or `DEFAULT_LANG` for
`[[…]]`. For two languages of one printing (風神 in Japanese and Traditional Chinese) the card
opens in the reader's when it is one of them, otherwise in the first matching name's in
catalog order. A name spelled the same in English and on the JP printing (C.C.) leaves the
printing open as well, and the card opens as its reader reads cards: the EN printing in
English, the JP printing in Japanese, or the JP printing in Traditional Chinese. A price
look-up prices that printing. Nothing else follows the reader: a name of one language opens in
it whoever asks, and a list holds the same cards in the same order. An EN-only card with
a Traditional Chinese name can open in Traditional Chinese on its EN printing. When the printing
has no name in the requested language, it opens in its printed language. Untranslated effect
text is shown as printed. Autocomplete suggestions show the name and number of the printing they
open, in its opening language. The command takes the query and nothing else. "Small image" draws
the image as a thumbnail beside the name and the type line instead (a section with an
accessory), and "Large image" brings it back. The size is part of every control's `custom_id`,
so the language buttons, printings, evolved and other-face buttons, mentioned cards, reset and a
private copy for someone else all keep the image as it is shown.

Several matching cards are a list in a container, the same for a name, a card number and a price
look-up: the line that asks to pick, then rows of buttons. A row holds two candidates
(`CHOICES_PER_ROW` in `search/lookup.ts`): Discord wraps a row that does not fit its width into
lines of one or two, and card names are long. Two to nine cards are all offered, in up to five
rows. Of ten or more only the first row is, with how many more there are and, in a row of its
own, a link to all of them on the site. Candidates are listed best match first, in the same
order as autocomplete's suggestions: a whole name, then names that start with what was typed,
then names that contain it, then names that are a typo away. So the row offered of ten or more
holds the names that start with the text. Equally good matches are listed by card number, read
the way a reader counts (digits by value, so LD2 before LD10): the number of the printing that
matched, or for a name the number of the printing its first matching name is read on, whoever
asks. A reply that is only a sentence ("not found") is a single text without a container. A
line said about a card ("Did you mean …?") is a text above its container.

The list of a card look-up ends with the language buttons of a card reply: those of the
languages any of the cards listed can be read in, and no row when that is one alone. A name is
answered in the language it was typed in. If the first name is spelled the same in two languages,
the reader's settles which, as for a card. Where that chooses the first card's printing too
(C.C.), the list is one typed in the reader's language. Between Japanese and Traditional Chinese
the list takes the reader's only when every button would still open the same printing, and
otherwise starts in the first match's catalog language. A card number, whole or its first
characters, says nothing of the language its reader wants: its list is worded in the reader's
language, and names the cards in Japanese as a card opens (in English for an EN number).
Pressing a language redraws the list with the cards named in it, the wording as it was, and each
button opening what that language's button on the card leads to: Japanese and Traditional
Chinese on the JP printing, English on the EN one, each under the
number of that printing (a number typed stays as typed). A card without that text stays as it is
printed. So a card picked from a list opens in the language the list was read in, as a name
typed whole opens in the language it was typed in. The language buttons carry the query instead
of a card (`v3:list:<lang of the wording>:<lang of the names>:<user id>:<query>`), and the
look-up is run again; a query too long for a `custom_id` gets no such row. The list of a price
look-up has none either: a preview has no language to switch, so its list reads in the one the
preview will.

Discord's limits for such a message are 40 components and 4,000 characters over all texts.
The fullest card of the real data needs 31 and about 640. The builder keeps to both whatever
the data holds: parts past the fourth share the last text, which bounds the components, and
card text is cut with "…" where the message is full.

### Controls

A card reply carries up to four rows of components inside its container:

1. The languages the card can be read in, of 日本語, English and 繁中: a language it lacks has
   no button, and a card with one language has no such row.
2. The card's own buttons: evolved/base (with the Evolve icon when it is uploaded), other face,
   and reset (↺) once the reply shows another printing, face or card than it started with.
   Another language of what it started with is not that: reset stays away while the button
   of the language it started in leads back there. The row is absent when it would be empty.
3. Cards the card text mentions, each once: a button each for one to three, one select
   ("Related cards") for four or more. Discord cannot make words inside a text act on the
   bot, so the references the site underlines become controls. A base card and its evolved card
   of the same name are one entry; a two-faced card is listed once for each face the text names
   (the face whose `name_concept_id` is the annotation's name concept), and its control opens
   that face. Which cards a text names does not depend on the language shown, and only JP text
   is annotated with card names, so an EN printing takes them from the JP text of the same
   card; a card printed only in EN has none. Labels are in the language shown. Each control
   carries the mentioned card's class icon when that emoji is uploaded.
4. Printings, when the card has more than one. A printing is listed under its card number, else
   the code printed on it, else the site's words for having none ("No card number"): a few
   promotional printings have neither, and Discord refuses a message with an empty label.

The rows of mentioned cards and of printings each have a line of small print above them that
says what they list, in the words of the site's card page: "Related cards", and "Printings"
with how many there are. A select of mentioned cards has the count as well. When the card has
more printings than a select holds (25), the same line says so. The line is there only with
its row. The first two rows have none: their buttons say what they do.

The row under the container holds the site link and "View prices" when available. The image-size
button names the size it switches to and appears when the card has an image. On a public reply,
"Hide controls" lets the asker remove the controls and keep the current image size. Anyone else
who presses it receives a private message. Private replies can be dismissed through Discord.

Everything a control needs travels in its `custom_id`, so the bot keeps no state and old
messages keep working after a restart:
`v3:<action>:<image>:<int_id>:<lang>:<face>:<origin int_id>:<origin lang>:<origin face>[:<user id>]`
(76 characters at most; Discord allows 100). `<image>` is `l` or `s`, the size the control draws
the image at. The origin is what the reply showed first; the reset button returns to it and is
only there while the reply shows another printing, face or card. A control written in an earlier
format is answered privately with "the bot was updated, search again", and its message stays.

The small print says where a shown translation comes from, as the site does: "Machine translation"
for a machine translation, plus the proofreading notice only when a part is marked low
confidence. A section that only defines a token (name, class, type, traits, cost and stats)
does not count: it is assembled from adopted names and has no wording of its own. The check
reads the text's annotations, not its characters (`isTokenDefinition` in `reply/card.ts`).

### Icons

A card reply draws the cost, attack and defense, and the markers in card text (Fanfare, Evolve,
Act, cost crystals, class symbols …) with **application emojis**: images the Discord application
owns and may use in any server or DM without extra permissions. The card's class is the same
kind of emoji, written before the name in the heading.

- The images are the site's own files, read from `web/src/assets` when they are uploaded and
  not copied into `discord-bot/`: `official/texticon/` (card-text symbols), `official/class/` (class
  icons) and `card-labels/cost/` (our cost crystals).
- The condition badges of the price preview are drawn by the bot itself (`price/badges.ts`): a
  rounded square in the badge's colour with the grade in white strokes, no font and no outside
  artwork.
- The files under `web/src/assets/official/` are official artwork, not covered by this
  repository's licence (see the README in that directory). The bot uses them only as the site
  does, as part of sve-kit; do not reuse the uploaded emojis for anything else.
- `bun run register` uploads them, drawn at 128×128, under names that carry a hash of the image
  (`sve_evolve_1a2b3c4d`). Running it again uploads nothing; a changed image is uploaded under
  its new name and the outdated emoji is deleted. Emojis without the `sve_` prefix are left
  alone. It needs a repository checkout and the `@napi-rs/canvas` renderer, which the running
  bot does not load.
- The bot reads the emoji list when it starts, so restart it after uploading. A marker without
  an uploaded emoji is written as text (`【進化】`), as are the wide Quick and UB labels and
  costs above 10; a class without one leaves the heading as the name alone.

### Log lines

Each handled event records the event name, the time (ISO 8601, UTC) and numeric measurements.
Card queries use `message`, `command` or `control`. Private previews use `price-command`,
`price-card` (the price button of a card) or `price-control`. The card button of a preview uses
`price-view-card`. A `user_install` value of 1 identifies the user-install authorization path.

| Field                       | Meaning                                                                 |
| --------------------------- | ----------------------------------------------------------------------- |
| `draw_ms`                   | Looking the card up and building the reply; includes `price_ms`         |
| `image_ms`, `image_bytes`   | Reading the card image from the export root                             |
| `image_kept`                | The edit kept the image the message already had; nothing was uploaded   |
| `reply_ms`                  | Discord: sending a new message, the upload included                     |
| `update_ms`                 | Discord: editing the message a control sits on                          |
| `defer_ms`, `edit_ms`       | Discord, price previews: the deferral, then the edit with the upload    |
| `price_ms`                  | Loading the quotes, all of the following                                |
| `price_access_ms`           | Reading the Access credentials                                          |
| `price_<file>_ms`, `_bytes` | Downloading `index`, `shops` and `latest` (the last two in parallel)    |
| `price_kept`                | A button drew from the quotes the shown preview holds; none were loaded |

Failures record the error class, the class of its cause when available, the timed event
that failed, and Discord's numeric API code and HTTP status when available. The error's
message is never written: it can quote what was sent.

A start that fails says more, since nobody has written anything to the bot yet and it cannot be
put right without the reason. `settings-failed` carries `reason`, a sentence from this
repository that names the setting and never repeats its value (`DEFAULT_LANG must be zh-Hant, ja
or en`, or that `EXPORT_ROOT` has no `snapshots` directory). `start-failed` carries `step`
(`register`, `data` or `connect`) and, as `code`, a system error code for a file or network error
(`ENOENT`, `ECONNREFUSED`) or discord.js's for a refused login (`TokenInvalid`); any other value
in that place is left out.

A control that leaves the image as it is (another language of the same printing, the image size,
hiding the controls) edits the message with the attachment it already has, by id, instead of
uploading the same file again. If Discord refuses that edit, the line `image-keep-failed` is
logged and the image is uploaded as before.

### Settings

One `KEY=value` file, by default `~/.config/svekit-bot/dev.env`; pass `--env <file>` or set
`SVEKIT_BOT_ENV` for another. It holds the bot token, so the bot refuses to start unless only
its owner can read the file (`chmod 600`). The token is never logged.

| Key                       | Required | Meaning                                                                   |
| ------------------------- | -------- | ------------------------------------------------------------------------- |
| `DISCORD_TOKEN`           | yes      | Bot token                                                                 |
| `DISCORD_APPLICATION_ID`  | yes      | Application id                                                            |
| `ALLOWED_GUILD_IDS`       | yes      | Comma-separated guild ids the bot serves                                  |
| `EXPORT_ROOT`             | yes      | Local export root (the directory holding `snapshots/` and `images/`)      |
| `SNAPSHOT_ENTRY`          | no       | `preview` (default) or `index` for a release root                         |
| `ALLOWED_USER_IDS`        | no       | Users answered, prices included, through their own install elsewhere      |
| `ALLOWED_CHANNEL_IDS`     | no       | Answer `[[…]]` only in these channels and their threads                   |
| `CACHE_DIR`               | no       | Disk cache for content-addressed snapshot files                           |
| `SITE_URL`                | no       | Site origin for card links; without it replies carry no links             |
| `PRICE_ORIGIN`            | no       | HTTPS origin of the site the quotes are read from; with the next, or none |
| `PRICE_ACCESS_FILE`       | no       | `KEY=value` file with the id and secret of its Access service token       |
| `PRICE_SHOP_ORDER`        | no       | Shops of a price preview listed shop by shop, in order: ids or names      |
| `PRICE_INDEX_TTL_SECONDS` | no       | Maximum seconds since the last price index confirmation (default 60)      |
| `PRICE_CACHE_MIB`         | no       | Memory for price files held between look-ups, in MiB (default 64)         |
| `DEFAULT_LANG`            | no       | `zh-Hant` (default), `ja` or `en`: the reader's language for `[[…]]`      |

```bash
bun run check       # load the settings and the data, then exit (no connection)
bun run register    # bulk overwrite the global commands, then upload icons
bun run dev         # run the gateway source with Bun and restart on source changes
bun run start       # build the gateway bundle and run it with Bun
```

`dev` is an alias for `dev:watch`. `start`, `check` and `register` build
`dist/gateway.mjs` with `build:gateway` and run it with Bun. The bot decodes snapshots on the
main thread so its bundles can run without a separate snapshot worker script.

## Commands

Run `bun install` in `web/` and in `discord-bot/` first.

```bash
bun run test        # Run the Discord bot tests with Bun
bun run typecheck
bun run lint
bun run try -- --root <export root> --query "BP04-124"
bun run try -- --root <export root> "what does [[Goblin Princess]] do"
bun run try -- --root <export root> --emoji --query "BP04-124"   # icons written as <:name:0>
bun run try -- --root <export root> --control "v3:lang:l:60593:ja:0:60593:zh:0"   # what a pressed control shows
bun run try -- --root <export root> --site https://svekit.example.invalid --price --query BP18-080   # made-up quotes
bun run build       # standalone offline CLI at dist/bot.mjs
```

The offline CLI bundle keeps its Node.js target so it can run with either Node.js or Bun.

`--root` is a local export root (the directory holding `snapshots/` and `images/`); add
`--entry index` for a release root instead of a preview root.
