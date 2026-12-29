// Self-installs .githooks via core.hooksPath on `pnpm install`; no-ops outside a git repo (Docker builds that don't copy .git).
import { execSync, spawnSync } from 'node:child_process';
import { chmodSync, existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const FRONTEND_DIR = dirname(dirname(fileURLToPath(import.meta.url)));

function repoRoot() {
  try {
    return execSync('git rev-parse --show-toplevel', {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
  } catch {
    return null;
  }
}

function installSmokeBrowsers() {
  // Mirrors playwright.config.ts engine-per-OS: `chromium` pulls Chrome plus the
  // headless shell Playwright launches by default; webkit elsewhere.
  const engine = process.platform === 'win32' ? 'chromium' : 'webkit';
  const manualCmd = `cd frontend && pnpm exec playwright install ${engine}`;
  try {
    const require = createRequire(import.meta.url);
    const cli = require.resolve('@playwright/test/cli');
    const res = spawnSync(process.execPath, [cli, 'install', engine], {
      cwd: FRONTEND_DIR,
      stdio: 'inherit',
      timeout: 10 * 60 * 1000,
    });
    if (res.error || res.status !== 0) {
      const detail = res.error ? res.error.message : `exit code ${res.status}`;
      console.error(`[smoke-setup] WARNING: Playwright ${engine} install failed (${detail}). Run "${manualCmd}" before pushing.`);
    }
  } catch (err) {
    console.error(`[smoke-setup] WARNING: could not run Playwright browser install (${err.message}). Run "${manualCmd}" before pushing.`);
  }
}

const root = repoRoot();
if (!root) process.exit(0);

try {
  // Never take core.hooksPath from another owner (an identity guard that chains
  // .githooks sits there); replacing it would silently switch that guard off.
  let current = '';
  try {
    current = execSync('git config --get core.hooksPath', { cwd: root, encoding: 'utf8' }).trim();
  } catch { /* unset */ }
  if (!current) execSync('git config core.hooksPath .githooks', { cwd: root, stdio: 'ignore' });
  const hook = join(root, '.githooks', 'pre-push');
  if (existsSync(hook)) {
    try { chmodSync(hook, 0o755); } catch { /* Windows filesystems carry no exec bit */ }
  }
} catch {
  // git not on PATH — the hook stays inert until git is available.
}

installSmokeBrowsers();
