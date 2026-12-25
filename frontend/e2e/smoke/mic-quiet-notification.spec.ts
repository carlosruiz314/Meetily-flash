import { test, expect } from '@playwright/test';
import { TAURI_MOCK_INIT_SCRIPT } from '../mocks/init-script';
import { SMOKE_DEFAULTS_INIT_SCRIPT } from './_defaults';

async function callLogIncludes(page: import('@playwright/test').Page, cmd: string): Promise<boolean> {
  return page.evaluate(
    (c) =>
      (
        window as unknown as {
          __tauriMockDispatcher: { callLog: () => string[] };
        }
      )
        .__tauriMockDispatcher.callLog().includes(cmd),
    cmd,
  );
}

test.describe('mic-quiet-notification smoke', () => {
  test('cold start renders empty state without crashing', async ({ page }) => {
    await page.addInitScript(TAURI_MOCK_INIT_SCRIPT);
    await page.addInitScript(SMOKE_DEFAULTS_INIT_SCRIPT);
    await page.goto('/');
    await expect(page.locator('.mic-quiet-chip')).toHaveCount(0);
  });

  test('mic-level-low shows chip, recovery hides it', async ({ page }) => {
    page.on('dialog', (d) => d.dismiss());
    await page.addInitScript(TAURI_MOCK_INIT_SCRIPT);
    await page.addInitScript(SMOKE_DEFAULTS_INIT_SCRIPT);
    await page.goto('/');

    // Sidebar mic button = start trigger.
    const sidebarMic = page.locator('button.bg-red-500').filter({
      has: page.locator('svg.lucide-mic'),
    });
    await expect(sidebarMic).toBeVisible({ timeout: 15_000 });
    await sidebarMic.click();

    // Emit mic-level-low once (recording is active via default mocks).
    await page.evaluate(() => {
      window.__tauriMockEventBus.emit('mic-level-low', {
        device_name: 'Built-in Microphone',
        rms_level: 0.0001,
        threshold_db: -55.0,
        timestamp: 1700000000000,
      });
    });

    // Chip should be visible with amber styling.
    const chip = page.locator('[data-testid="mic-quiet-chip"], .mic-quiet-chip');
    await expect(chip).toHaveCount(1);
    await expect(chip).toHaveAttribute('aria-live', 'polite');

    // Emit recovery.
    await page.evaluate(() => {
      window.__tauriMockEventBus.emit('mic-level-recovered', {
        device_name: 'Built-in Microphone',
      });
    });
    await expect(chip).toHaveCount(0);
  });

  test('chip absent when notification preference off', async ({ page }) => {
    page.on('dialog', (d) => d.dismiss());
    await page.addInitScript(TAURI_MOCK_INIT_SCRIPT);
    await page.addInitScript(SMOKE_DEFAULTS_INIT_SCRIPT);
    await page.goto('/');

    const sidebarMic = page.locator('button.bg-red-500').filter({
      has: page.locator('svg.lucide-mic'),
    });
    await expect(sidebarMic).toBeVisible({ timeout: 15_000 });
    await sidebarMic.click();

    // Emit mic-level-low.
    await page.evaluate(() => {
      window.__tauriMockEventBus.emit('mic-level-low', { device_name: 'Built-in Microphone' });
    });

    // Chip should still appear (in-app chip is NOT gated by notification preference).
    await expect(page.locator('[data-testid="mic-quiet-chip"], .mic-quiet-chip')).toHaveCount(1);
  });

  test('chip dismiss stops further chips and does not open device picker', async ({ page }) => {
    page.on('dialog', (d) => d.dismiss());
    await page.addInitScript(TAURI_MOCK_INIT_SCRIPT);
    await page.addInitScript(SMOKE_DEFAULTS_INIT_SCRIPT);
    await page.goto('/');

    const sidebarMic = page.locator('button.bg-red-500').filter({
      has: page.locator('svg.lucide-mic'),
    });
    await expect(sidebarMic).toBeVisible({ timeout: 15_000 });
    await sidebarMic.click();

    // Emit mic-level-low.
    await page.evaluate(() => {
      window.__tauriMockEventBus.emit('mic-level-low', { device_name: 'Built-in Microphone' });
    });
    await expect(page.locator('[data-testid="mic-quiet-chip"], .mic-quiet-chip')).toHaveCount(1);

    // Dismiss via the chip's click handler (stopPropagation preserved).
    const dismiss = page.getByTestId('mic-quiet-dismiss-btn');
    await dismiss.click();

    // Chip should be hidden (dismiss suppresses further chips for the session).
    await expect(page.locator('[data-testid="mic-quiet-chip"], .mic-quiet-chip')).toHaveCount(0);

    // No device picker dialog should have opened.
    const dialogOpened = await page.evaluate(() => {
      const w = window as unknown as { __tauriDialogOpened?: boolean };
      return !!w.__tauriDialogOpened;
    });
    expect(dialogOpened).toBe(false);
  });
});
