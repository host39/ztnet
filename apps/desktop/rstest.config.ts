import path from "node:path";
import { defineConfig } from "@rstest/core";

export default defineConfig({
  include: ["src/**/*.test.ts"],
  resolve: { alias: { "@app": path.join(import.meta.dirname, "src") } },
});
