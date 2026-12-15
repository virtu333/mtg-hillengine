import { defineConfig, devices } from "@playwright/test";

/**
 * Team table E2E: the built client (`vite build`, team mode, new table)
 * against a real phase-server that each test file starts (e2e-team/harness).
 * Two seats per game: browser contexts, or a protocol seat for the side whose
 * clicks don't matter. Build first: ./scripts/build-wasm.sh wasm-dev,
 * `pnpm exec vite build`, `cargo build -p phase-server` (see e2e-team/README.md).
 *
 * `test.fail()` marks a known bug that is not fixed yet: the test reproduces
 * it and passes while it fails. When the fix lands the run reports it as an
 * unexpected pass, and the marker comes off.
 */
const PREVIEW_URL = "http://127.0.0.1:4180";

export default defineConfig({
  testDir: "./e2e-team",
  outputDir: "./test-results-team",
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  workers: process.env.CI ? 2 : 1,
  fullyParallel: false,
  timeout: 120_000,
  expect: { timeout: 15_000 },
  reporter: process.env.CI ? [["list"], ["github"]] : "list",
  use: {
    baseURL: PREVIEW_URL,
    locale: "en-US",
    serviceWorkers: "block",
    trace: process.env.CI ? "retain-on-failure" : "off",
    screenshot: "only-on-failure",
  },
  projects: [{
    name: "chromium",
    use: {
      ...devices["Desktop Chrome"],
      viewport: { width: 1440, height: 900 },
      // A machine whose Chromium doesn't match this Playwright points at its own.
      ...(process.env.PW_CHROMIUM_PATH ? { launchOptions: { executablePath: process.env.PW_CHROMIUM_PATH } } : {}),
    },
  }],
  // E2E_NO_WEB=1: protocol-only runs that don't need the built client.
  webServer: process.env.E2E_NO_WEB ? undefined : {
    command: "pnpm exec vite preview --host 127.0.0.1 --port 4180 --strictPort",
    url: PREVIEW_URL,
    reuseExistingServer: !process.env.CI,
  },
});
