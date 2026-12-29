#!/usr/bin/env node
/**
 * Vulkan build entry point (replaces the former run_vulkan_windows.bat).
 *
 * Forces the Vulkan GPU feature through tauri-auto.js and, on Windows, when the
 * repository path contains non-ASCII characters (e.g. an accented username),
 * redirects CARGO_TARGET_DIR through an ASCII-only junction. MSBuild's
 * FileTracker (FTK1011) and mspdbsrv.exe fail on paths with non-ASCII
 * characters, so cargo's build output must never sit under such a path.
 *
 * Usage: node scripts/setup-vulkan-build.mjs [dev|build]
 */

import { execSync } from 'child_process';
import os from 'os';
import fs from 'fs';
import path from 'path';

const command = process.argv[2] === 'build' ? 'build' : 'dev';
const repoRoot = path.resolve(import.meta.dirname, '..');
const platform = os.platform();

function isAscii(str) {
  return /^[\x00-\x7F]*$/.test(str);
}

// Windows + non-ASCII repo path: route cargo output through an ASCII junction.
// The junction target matches the one documented in the repo: C:\mf -> <repo>\target
if (platform === 'win32' && !isAscii(repoRoot) && !process.env.CARGO_TARGET_DIR) {
  const junction = 'C:\\mf';
  if (!fs.existsSync(junction)) {
    try {
      fs.symlinkSync(path.join(repoRoot, 'target'), junction, 'junction');
      console.log(`Created junction ${junction} -> ${path.join(repoRoot, 'target')}`);
    } catch (err) {
      console.warn(`Could not create junction ${junction}: ${err.message}`);
    }
  }
  process.env.CARGO_TARGET_DIR = junction;
  console.log(`Non-ASCII repo path detected; CARGO_TARGET_DIR=${junction}`);
}

// Force the vulkan feature — tauri-auto.js honours TAURI_GPU_FEATURE.
process.env.TAURI_GPU_FEATURE = 'vulkan';

console.log(`🚀 Running: tauri ${command} with features: vulkan`);

try {
  execSync(`node scripts/tauri-auto.js ${command}`, { stdio: 'inherit' });
} catch (err) {
  process.exit(err.status || 1);
}
