import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The film window's page. It goes into that program (scripts/build-player.mjs), not into the app.
export default defineConfig({
  plugins: [react()],
  base: "./",
  publicDir: false,
  build: { target: "es2022", outDir: "dist-player", emptyOutDir: true, sourcemap: false, rollupOptions: { input: "player.html" } },
});
