import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    fs: { deny: ['.env', '.env.*', '*.{crt,pem}', '**/.git/**', '**/*.local.json', '**/src-tauri/target/**', '**/deliverables/**'] },
    watch: { ignored: ['**/src-tauri/**', '**/.tools/**', '**/test-results/**', '**/deliverables/**', '**/ui-agent/dist/**', '**/ui-agent/.data/**'] },
  },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  build: { target: ['chrome110', 'safari16'] },
});
