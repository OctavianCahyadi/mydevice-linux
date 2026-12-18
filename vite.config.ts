import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// Dev mode: run `mydevice-server` on 127.0.0.1:8787 and let Vite proxy the API to it,
// so the session cookie stays same-origin. Override with MYDEVICE_DEV_API if needed.
const apiTarget = process.env.MYDEVICE_DEV_API || "http://127.0.0.1:8787";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    proxy: {
      "/api": { target: apiTarget, changeOrigin: false },
    },
  },
});
