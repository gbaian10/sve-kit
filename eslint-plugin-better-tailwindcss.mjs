import { createRequire } from "node:module"
import { fileURLToPath } from "node:url"

const webPackage = new URL("./web/package.json", import.meta.url)
const loadWebPackage = createRequire(webPackage)
const plugin = loadWebPackage("eslint-plugin-better-tailwindcss")
const cwd = fileURLToPath(new URL(".", webPackage))

// Tailwind resolves its installation and stylesheet from the lint command's working directory.
const rules = Object.fromEntries(
  Object.entries(plugin.rules).map(([name, rule]) => [
    name,
    {
      ...rule,
      create(context) {
        const settings = {
          ...context.settings,
          "better-tailwindcss": { ...context.settings["better-tailwindcss"], cwd },
        }
        return rule.create(Object.create(context, { settings: { value: settings } }))
      },
    },
  ]),
)

export default { ...plugin, rules }
