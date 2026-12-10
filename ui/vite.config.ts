import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// `npm run dev` sends /api to the mock (`npm run mock`). To develop against the real program instead:
//   HERSIR_API=http://127.0.0.1:<port> npm run dev
const api = process.env.HERSIR_API ?? 'http://127.0.0.1:8787';

export default defineConfig({
  base: './',
  plugins: [react()],
  server: {
    port: 5173,
    proxy: {
      '/api': {
        target: api,
        changeOrigin: true,
        // The program refuses an Origin that is not its own address.
        configure(proxy) {
          proxy.on('proxyReq', (request) => request.setHeader('origin', api));
        },
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
    cssCodeSplit: false,
    reportCompressedSize: true,
  },
});
