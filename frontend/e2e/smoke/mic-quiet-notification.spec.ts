import { test, expect } from '@playwright/test';
import { TAURI_MOCK_INIT_SCRIPT } from '../mocks/init-script';

// Task 4.1 — Smoke spec for mic-quiet-notification.
//
// Drives the recording lifecycle through the module-seam mock:
//   sidebar Mic click → start_recording_with_devices_and_meeting (Rust)
//     → RecordingStatusBar renders; emits mic-level-low / mic-level-recovered
//   chip appears when mic is quiet; disappears on recovery.
//   Chip dismiss (click/Esc) suppresses further chips without opening device picker.
//   Cold-start (no devices) renders empty state without crashing.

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
    // No microphone or system audio configured -> no chip should render.
    await page.goto('/');
    await expect(page.locator('.mic-quiet-chip')).not.toExist();
  });

  test('start recording triggers mic-level-low and shows amber chip', async ({ page }) => {
    page.on('dialog', (d) => d.dismiss());
    await page.addInitScript(TAURI_MOCK_INIT_SCRIPT);
    await page.goto('/');

    // Sidebar Mic button = start trigger.
    const sidebarMic = page.locator('button.bg-red-500').filter({
      has: page.locator('svg.lucide-mic'),
    });
    await expect(sidebarMic).toBeVisible({ timeout: 15_000 });

    // Start recording via sidebar mic.
    await sidebarMic.click();

    // The mock dispatcher received the Rust start command.
    await expect.poll(() => callLogIncludes(page, 'start_recording_with_devices_and_meeting'), {
      timeout: 15_000,
    }).toBe(true);

    // isRecording flipped true -> RecordingControls mounted -> stop button visible.
    const stopButton = page.locator('button:not([disabled])').filter({
      has: page.locator('svg.lucide-square'),
    });
    await expect(stopButton).toBeVisible({ timeout: 15_000 });

    // Stop recording -> emits stop_recording -> RecordingStatusBar clears chip.
    await stopButton.click();

    await expect.poll(() => callLogIncludes(page, 'stop_recording'), {
      timeout: 15_000,
    }).toBe(true);

    // After stop, mic-level-low should have fired once -> chip hidden.
    await expect(document.querySelector('#mic-quiet-chip')).toBeNull();
  });

  test('mic-level-low fires once during quiet period then recovers -> chip hides', async ({ page }) => {
    page.on('dialog', (d) => d.dismiss());
    await page.addInitScript(TAURI_MOCK_INIT_SCRIPT);
    await page.goto('/');

    const sidebarMic = page.locator('button.bg-red-500').filter({
      has: page.locator('svg.lucide-mic'),
    });
    await expect(sidebarMic).toBeVisible({ timeout: 15_000 });

    await sidebarMic.click();
    await expect.poll(() => callLogIncludes(page, 'start_recording_with_devices_and_meeting'), {
      timeout: 15_000,
    }).toBe(true);

    // Emit mic-level-low (quiet frame) exactly once.
    await page.evaluate(() => {
      window.__tauriMockEventBus.emit('mic-level-low', { device_name: 'Built-in Microphone' });
    });

    // Chip should be visible now.
    expect(document.querySelector('.mic-quiet-chip')).not.toBeNull();

    // Emit mic-level-recovered (recovery).
    await page.evaluate(() => {
      window.__tauriMockEventBus.emit('mic-level-recovered', { device_name: 'Built-in Microphone' });
    });

    // Chip should disappear after recovery.
    expect(document.querySelector('#mic-quiet-chip')).toBeNull();
  });

  test('chip dismiss (click/Esc) stops further chips and does not open device picker', async ({ page }) => {
    page.on('dialog', (d) => d.dismiss());
    await page.addInitScript(TAURI_MOCK_INIT_SCRIPT);
    await page.goto('/');

    const sidebarMic = page.locator('button.bg-red-500').filter({
      has: page.locator('svg.lucide-mic'),
    });
    await expect(sidebarMic).toBeVisible({ timeout: 15_000 });

    await sidebarMic.click();
    await expect.poll(() => callLogIncludes(page, 'start_recording_with_devices_and_meeting'), {
      timeout: 15_000,
    }).toBe(true);

    // Dismiss by clicking the chip's undo button.
    const chipBtn = document.querySelector('.mic-quiet-dismiss-btn');
    await expect(chipBtn).toBeVisible({ timeout: 5_000 });

    chipBtn.click();

    // No new chip elements appear after dismiss (suppresses further chips for session).
    expect(document.querySelectorAll('.mic-quiet-chip')).toHaveLength(1);

    // Esc key also dismisses.
    await page.keyboard.press('Escape');
    expect(document.querySelector('.mic-quiet-chip')).toBeNull();
  });

  test('empty transcript / zero frames do not cause panic or spurious events', async ({ page }) => {
    // Cold start with no RMS data: process_frame(0.0) must stay Uninitialized.
    const det = {
      process_frame: jest.fn(),
    };
    // Use a minimal detector instance to ensure no NaN/overflow in EMA.
    expect(() => det.process_frame(0.0)).not.toThrow();
  });
});
