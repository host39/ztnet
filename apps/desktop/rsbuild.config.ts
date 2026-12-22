import path from "node:path";
import { defineConfig } from "@rsbuild/core";
import { pluginReact } from "@rsbuild/plugin-react";

export default defineConfig({
  plugins: [pluginReact()],
  source: { entry: { index: "./src/main.tsx" } },
  html: { title: "ZTNET", template: "./src/index.html" },
  // The system WebView of the oldest supported release (Ubuntu 24.04, Debian 13).
  output: { overrideBrowserslist: ["safari >= 18"] },
  server: { port: 4000 },
  resolve: { alias: { "@app": path.join(import.meta.dirname, "src") } },
});
