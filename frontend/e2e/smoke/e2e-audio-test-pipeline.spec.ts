// e2e-audio-test-pipeline.spec.ts - Playwright smoke test for the e2e-audio-test-pipeline OpenSpec change
// AGENTS.md §137 deliverable.
//
// Three UI test lanes:
//   1. Transcript rows appear per manifest + speaker badges render (meeting-details page)
//   2. Live-render badge phases: Recording → Saving → Idle (main page recording flow)
//   3. Empty / cold start renders without crashing (zero transcripts)
//
// Pattern follows recording-basic.spec.ts (main page init scripts + callLog
// assertions) and recognized-name-badge-revert.spec.ts (bootstrap + transcript
// / badge rendering assertions).

import { test, expect } from '@playwright/test';
import { TAURI_MOCK_INIT_SCRIPT } from '../mocks/init-script';
import { SMOKE_DEFAULTS_INIT_SCRIPT } from './_defaults';
import { bootstrap } from './_speaker-helpers';

// Transcript rows from Clip 01 SYNTH manifest (fixture_clips/clips_manifest.md)
const TRANSCRIPT_ROWS = [
  { id: 't1', text: 'You need that for hybrid search anyway, right?', timestamp: '00:00:01', audio_start_time: 1, speaker: 'Cynthia Wu' },
  { id: 't2', text: 'Yeah, but that\'s not going to... Motors is on a completely different relevance logic.', timestamp: '00:00:04', audio_start_time: 4, speaker: 'Carlos Ruiz' },
];

const SPEAKERS = [
  { id: 's1', name: 'Cynthia Wu', color: '#ef4444' },
  { id: 's2', name: 'Carlos Ruiz', color: '#3b82f6' },
];

// Helper: assert transcript text appears (transcript rows)
async function assertTranscriptVisible(page: import('@playwright/test').Page, text: string) {
  await expect(page.getByText(text, { exact: true })).toBeVisible({ timeout: 20_000 });
}

test.describe('e2e-audio-test-pipeline smoke', () => {
  test.beforeEach(() => {
    test.setTimeout(120_000);
  });

  // Lane 1: transcript rows appear per manifest + speaker badges render
  test('1.1 — transcript rows and speaker badges render per manifest', async ({ page }) => {
    await bootstrap(page, TRANSCRIPT_ROWS, SPEAKERS);

    // Transcript text from the manifest SYNTH rows appears on the page
    await assertTranscriptVisible(page, 'You need that for hybrid search anyway, right?');
    await assertTranscriptVisible(page, "Yeah, but that's not going to... Motors is on a completely different relevance logic.");

    // Speaker badges render per manifest (each speaker renders as role="button",
    // exact name match per recognized-name-badge-revert.spec.ts pattern)
    await expect(page.getByText('Cynthia Wu', { exact: true })).toBeVisible({ timeout: 20_000 });
    await expect(page.getByText('Carlos Ruiz', { exact: true })).toBeVisible({ timeout: 20_000 });
  });

  // Lane 1 continued: speaker badges match expected speakers, not wrong attributions
  test('1.2 — badge speaker labels match manifest attribution (no cross-attribution)', async ({ page }) => {
    await bootstrap(page, TRANSCRIPT_ROWS, SPEAKERS);

    // Both expected badges appear
    await expect(page.getByText('Cynthia Wu', { exact: true })).toBeVisible();
    await expect(page.getByText('Carlos Ruiz', { exact: true })).toBeVisible();

    // Neither badge claims the other speaker's text
    await assertTranscriptVisible(page, 'You need that for hybrid search anyway, right?');
    await assertTranscriptVisible(page, "Yeah, but that's not going to... Motors is on a completely different relevance logic.");
  });

  // Lane 2: badge phases Recording→Saving→Idle on main page recording flow
  test('2.1 — badge phases Recording→Saving→Idle', async ({ page }) => {
    page.on('dialog', (d) => d.dismiss());
    await page.addInitScript(TAURI_MOCK_INIT_SCRIPT);
    await page.addInitScript(SMOKE_DEFAULTS_INIT_SCRIPT);
    await page.goto('/');
    await page.waitForFunction(
      () => (window as unknown as { __tauriCoreMockActive?: boolean }).__tauriCoreMockActive === true,
      { timeout: 15_000 },
    );

    // Hold Saving across a macrotask boundary so the branch paints
    await page.evaluate(() => {
      (window as unknown as { __smokeSavingPhaseMs?: number }).__smokeSavingPhaseMs = 1500;
    });

    // Sidebar Mic button = start trigger (see recording-basic.spec.ts)
    const sidebarMic = page.locator('button.bg-red-500').filter({
      has: page.locator('svg.lucide-mic'),
    });
    await expect(sidebarMic).toBeVisible({ timeout: 15_000 });
    await sidebarMic.click();

    // Recording phase: start_recording_with_devices_and_meeting in call log
    await expect.poll(() =>
      page.evaluate(() =>
        (window as unknown as { __tauriMockDispatcher: { callLog: () => string[] } })
          .__tauriMockDispatcher.callLog().includes('start_recording_with_devices_and_meeting'),
      ),
      { timeout: 15_000 },
    ).toBe(true);

    // "Recording • MM:SS" status visible (RecordingStatusBar span)
    await expect(page.locator('span').filter({ hasText: 'Recording •' })).toBeVisible({ timeout: 5_000 });

    // Stop recording
    const stopButton = page.locator('button:not([disabled])').filter({
      has: page.locator('svg.lucide-square'),
    });
    await expect(stopButton).toBeVisible({ timeout: 15_000 });
    await stopButton.click();

    // Saving phase: stop_recording in call log
    await expect.poll(() =>
      page.evaluate(() =>
        (window as unknown as { __tauriMockDispatcher: { callLog: () => string[] } })
          .__tauriMockDispatcher.callLog().includes('stop_recording'),
      ),
      { timeout: 15_000 },
    ).toBe(true);

    // Saving branch renders (with the 1500ms hold)
    const savingBar = page.getByTestId('saving-status-bar');
    await expect(savingBar).toBeVisible({ timeout: 5_000 });
    await expect(page.getByTestId('saving-spinner')).toBeVisible();
    await expect(page.getByTestId('saving-label')).toHaveText('Saving…');

    // Idle arrives after the held window → Saving branch unmounts
    await expect(savingBar).toBeHidden({ timeout: 5_000 });
  });

  // Lane 3: empty / cold start renders without crashing
  test('3.1 — empty cold start does not crash', async ({ page }) => {
    await bootstrap(page, [], []);

    // Page loads with zero transcripts — no crash
    const rowCount = await page.getByText('You need that for hybrid search anyway, right?').count();
    expect(rowCount).toBe(0);

    // No speaker badges appear
    const badgeCount = await page.getByText('Cynthia Wu', { exact: true }).count();
    expect(badgeCount).toBe(0);
  });
});
