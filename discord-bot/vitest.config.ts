import { defineConfig } from "vitest/config"

export default defineConfig({
  // web's modules expect the constants its own Vite config injects. The decoder ids name the
  // browser caches of decoded data, which the bot does not keep.
  define: {
    __SVE_BUILD_ID__: JSON.stringify("discord-bot-test"),
    __SVE_SNAPSHOT_DECODER_ID__: JSON.stringify("discord-bot-test"),
    __SVE_SEARCH_DECODER_ID__: JSON.stringify("discord-bot-test"),
  },
  test: { maxWorkers: 4, include: ["src/**/*.test.ts"], environment: "node" },
})
