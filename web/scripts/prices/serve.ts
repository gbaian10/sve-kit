import { createReadStream, realpathSync, statSync } from "node:fs"
import path from "node:path"

import type { Plugin } from "vite"

import { priceCacheControl, priceKey, pricePath } from "../../src/prices/paths.ts"

export function serveLocalPriceFiles(directory: string | undefined): Plugin {
  return {
    name: "sve-local-price-files",
    configureServer(server) {
      if (directory && !path.isAbsolute(directory)) {
        throw new Error("SVE_PRICES_LOCAL_DIR must be an absolute path")
      }
      const root = directory ? realpathSync(directory) : undefined
      if (root !== undefined) {
        const repository = realpathSync(path.dirname(server.config.root))
        const relative = path.relative(repository, root)
        if (relative === "" || (!relative.startsWith(".." + path.sep) && relative !== "..")) {
          throw new Error("SVE_PRICES_LOCAL_DIR must be outside the repository")
        }
        if (!statSync(root).isDirectory())
          throw new Error("SVE_PRICES_LOCAL_DIR must be a directory")
      }
      server.middlewares.use((req, res, next) => {
        const pathname = req.url?.split("?", 1)[0] ?? ""
        if (!pricePath(pathname)) {
          next()
          return
        }
        const fail = (status: number) => {
          res.statusCode = status
          res.setHeader("Cache-Control", "no-store")
          res.end()
        }
        if (req.method !== "GET" && req.method !== "HEAD") {
          res.setHeader("Allow", "GET, HEAD")
          fail(405)
          return
        }
        const key = priceKey(pathname)
        if (root === undefined || key === undefined) {
          fail(404)
          return
        }
        const bound = server.httpServer?.address()
        if (
          !bound ||
          typeof bound === "string" ||
          (bound.address !== "127.0.0.1" && bound.address !== "::1")
        ) {
          fail(404)
          return
        }
        let file: string
        try {
          file = realpathSync(path.join(root, key))
          if (!file.startsWith(root + path.sep) || !statSync(file).isFile()) {
            fail(404)
            return
          }
        } catch {
          fail(404)
          return
        }
        res.setHeader("Cache-Control", priceCacheControl(key))
        res.setHeader("Content-Type", "application/json")
        if (req.method === "HEAD") {
          res.end()
          return
        }
        const stream = createReadStream(file)
        res.on("close", () => stream.destroy())
        stream.on("error", () => {
          if (res.headersSent) res.destroy()
          else fail(404)
        })
        stream.pipe(res)
      })
    },
  }
}
