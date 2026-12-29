'use client';

import { motion } from 'framer-motion';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';

interface MicLevelEventPayload {
  device_name?: string;
  rms_level?: number;
  threshold_db?: number;
  timestamp?: number;
}

interface RecordingStatusBarProps {
  isPaused?: boolean;
}

export const RecordingStatusBar: React.FC<RecordingStatusBarProps> = ({ isPaused = false }) => {
  const { activeDuration, isRecording, isSaving } = useRecordingState();

  // Display state synced from backend
  const [displaySeconds, setDisplaySeconds] = useState(0);
  const [gainDb, setGainDb] = useState<number | null>(null);

  // Mic-quiet chip: visible while the mic is in the quiet state.
  const [isMicQuiet, setIsMicQuiet] = useState(false);
  // Session-scoped dismissal: once dismissed, further mic-level-low events
  // must not re-show the chip until the next recording.
  const micQuietDismissedRef = useRef(false);

  // Sync with backend duration when it changes (handles refresh/navigation)
  useEffect(() => {
    if (activeDuration !== null) {
      // Round to nearest second to avoid decimal issues
      setDisplaySeconds(Math.floor(activeDuration));
    }
  }, [activeDuration]);

  // Reset mic-quiet state on mount so cold starts don't render the amber chip.
  useEffect(() => {
    setIsMicQuiet(false);
    micQuietDismissedRef.current = false;
  }, []);

  // Listen for normalizer gain events while recording; clear gain when recording stops.
  // Cancellation flag guards against the race where cleanup runs before listen() resolves.
  useEffect(() => {
    if (!isRecording) {
      setGainDb(null);
      return;
    }
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    listen<{ gain_db: number }>('audio-normalizer-gain', (event) => {
      setGainDb(event.payload.gain_db);
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [isRecording]);

  // Listen for mic-level-low / mic-level-recovered events while recording.
  // The chip is in-app (always visible during recording) regardless of the
  // OS-notification consent gate; the OS toast is gated separately.
  useEffect(() => {
    if (!isRecording) {
      setIsMicQuiet(false);
      micQuietDismissedRef.current = false;
      return;
    }
    let unlistenLow: (() => void) | undefined;
    let unlistenRecovered: (() => void) | undefined;
    let cancelled = false;
    listen<MicLevelEventPayload>('mic-level-low', (event) => {
      // Only show the chip if it wasn't dismissed for this session (task 3.3:
      // chip dismiss suppresses further chips for the session).
      if (!micQuietDismissedRef.current) {
        setIsMicQuiet(true);
      }
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenLow = fn;
    });
    listen<MicLevelEventPayload>('mic-level-recovered', (event) => {
      setIsMicQuiet(false);
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenRecovered = fn;
    });
    return () => {
      cancelled = true;
      unlistenLow?.();
      unlistenRecovered?.();
    };
  }, [isRecording]);

  const formatDuration = (seconds: number): string => {
    const mins = Math.floor(seconds / 60);
    const secs = seconds % 60;
    return `${mins.toString().padStart(2, '0')}:${secs.toString().padStart(2, '0')}`;
  };

  if (isSaving) {
    return (
      <motion.div
        initial={{ opacity: 0, y: -10 }}
        animate={{ opacity: 1, y: 0 }}
        exit={{ opacity: 0, y: -10 }}
        transition={{ duration: 0.2 }}
        className="flex items-center gap-2 px-3 py-2 bg-gray-50 rounded-lg mb-2"
        data-testid="saving-status-bar"
      >
        {/* Gray spinner — distinct from the red recording dot */}
        <svg
          className="w-3 h-3 animate-spin text-gray-400"
          xmlns="http://www.w3.org/2000/svg"
          fill="none"
          viewBox="0 0 24 24"
          aria-hidden="true"
          data-testid="saving-spinner"
        >
          <circle className="opacity-25" cx="12" cy="12" r="10" stroke="currentColor" strokeWidth="4" />
          <path className="opacity-75" fill="currentColor" d="M4 12a8 8 0 018-8v8H4z" />
        </svg>
        <span className="text-sm text-gray-500" data-testid="saving-label">Saving…</span>
      </motion.div>
    );
  }

  return (
    <motion.div
      initial={{ opacity: 0, y: -10 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: -10 }}
      transition={{ duration: 0.2 }}
      className="flex items-center gap-2 px-3 py-2 bg-gray-50 rounded-lg mb-2"
    >
      <div className={`w-2 h-2 rounded-full ${isPaused ? 'bg-orange-500' : 'bg-red-500 animate-pulse'}`} />
      <span className={`text-sm ${isPaused ? 'text-orange-700' : 'text-gray-700'}`}>
        {isPaused ? 'Paused' : 'Recording'} • {formatDuration(displaySeconds)}
      </span>
      {!isMicQuiet && (
      <span className="text-xs text-gray-400 ml-1">
        Gain: {gainDb !== null ? `${gainDb >= 0 ? '+' : ''}${gainDb.toFixed(1)} dB` : '—'}
      </span>
      )}
      {isMicQuiet && !micQuietDismissedRef.current && (
        <motion.div
          initial={{ opacity: 0, scale: 0.95 }}
          animate={{ opacity: 1, scale: 1 }}
          exit={{ opacity: 0, scale: 0.95 }}
          transition={{ duration: 0.2 }}
          role="status"
          aria-live="polite"
          data-testid="mic-quiet-chip"
          className="flex items-center gap-2 px-2 py-1 bg-amber-100 border border-amber-400 rounded text-amber-900 text-xs"
          onClick={(e) => {
            // Dismiss: stopPropagation so the click does not trigger other
            // affordances (device picker, etc.).
            e.stopPropagation();
            micQuietDismissedRef.current = true;
            setIsMicQuiet(false);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Escape' || e.key === 'Enter') {
              e.stopPropagation();
              micQuietDismissedRef.current = true;
              setIsMicQuiet(false);
            }
          }}
          tabIndex={0}
          data-testid-dismiss="mic-quiet-dismiss"
        >
          <svg className="w-3 h-3" xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 24 24" aria-hidden="true">
            <path stroke="currentColor" strokeWidth="2" d="M12 9v4m0 4h.01M10.29 3.86L1.82 18a2 2 0 001.71 3h16.94a2 2 0 001.71-3L13.71 3.86a2 2 0 00-3.42 0z" />
          </svg>
          <span>Mic level low</span>
          <span
            className="ml-1 cursor-pointer"
            aria-label="Dismiss"
            data-testid="mic-quiet-dismiss-btn"
            onClick={(e) => {
              e.stopPropagation();
              micQuietDismissedRef.current = true;
              setIsMicQuiet(false);
            }}
          >
            ✕
          </span>
        </motion.div>
      )}
    </motion.div>
  );
};
