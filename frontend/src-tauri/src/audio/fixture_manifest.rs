// Fixture manifest loader for the E2E audio test pipeline.
//
// WHY: the eval harness needs each clip's expected SYNTH transcript rows and
// EAR verdict to compute WER and per-speaker attribution. clips_manifest.md
// is the hand-curated ear-calibration record; parsing it keeps a single
// source of truth instead of a parallel JSON copy that would drift.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct SynthRow {
    /// Speaker label exactly as rendered ('Cynthia Wu', 'Speaker 2', …)
    pub speaker: String,
    /// Expected transcript text of the SYNTH row
    pub text: String,
    /// Row start time in seconds (from the manifest's span notation)
    pub start_secs: f64,
    /// Row end time in seconds
    pub end_secs: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EarVerdict {
    Pass,
    /// FAIL (partial) — some defects within the span
    FailPartial,
    Fail,
}

#[derive(Debug, Clone)]
pub struct ClipEntry {
    /// Manifest clip number ("01", "02", …)
    pub clip_number: String,
    /// Path to the audio file, from the manifest header line
    pub audio_path: PathBuf,
    pub synth_rows: Vec<SynthRow>,
    pub ear_verdict: EarVerdict,
}

/// Parse the clips manifest at `manifest_path`.
///
/// Fail-fast contract: any clip section that declares an audio path but has
/// no SYNTH rows, or an EAR RULING that is neither PASS nor a FAIL variant,
/// returns an Err naming the clip — the eval harness must never silently
/// score against an incomplete fixture.
pub fn parse_manifest(manifest_path: &std::path::Path) -> Result<Vec<ClipEntry>, String> {
    let content = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("cannot read {}: {}", manifest_path.display(), e))?;

    let mut clips: Vec<ClipEntry> = Vec::new();
    let mut current: Option<ClipEntry> = None;
    let mut in_after_section = false;

    for line in content.lines() {
        let trimmed = line.trim_start();

        // Clip header: "## Clip 01 — span [172.01-199.50]  C:\...\clip-01-172s.wav  [WORD-LOSS-FLAG]"
        if trimmed.starts_with("## Clip ") {
            if let Some(prev) = current.take() {
                push_clip(&mut clips, prev)?;
            }
            current = Some(parse_clip_header(trimmed)?);
            in_after_section = false;
            continue;
        }

        // EAR RULING: "### EAR RULING — Clip 03 (2026-10-06): FAIL (partial)"
        if trimmed.starts_with("### EAR RULING") {
            if let Some(ref mut clip) = current {
                clip.ear_verdict = parse_ear_verdict(trimmed)?;
            }
            continue;
        }

        // AFTER section toggle: "- AFTER (new render, SYNTH = the two machine lines):"
        if trimmed.starts_with("- AFTER") {
            in_after_section = true;
            continue;
        }
        if trimmed.starts_with("- BEFORE") {
            in_after_section = false;
            continue;
        }

        // SYNTH row: "  [  172.01-  199.50] 'Cynthia Wu' <<SYNTH: You need that..."
        if in_after_section {
            if let Some(synth_row) = parse_synth_row(trimmed) {
                if let Some(ref mut clip) = current {
                    clip.synth_rows.push(synth_row);
                }
            }
        }
    }

    if let Some(prev) = current.take() {
        push_clip(&mut clips, prev)?;
    }

    Ok(clips)
}

fn push_clip(clips: &mut Vec<ClipEntry>, clip: ClipEntry) -> Result<(), String> {
    if clip.synth_rows.is_empty() {
        return Err(format!(
            "clip {} has no SYNTH rows — incomplete fixture",
            clip.clip_number
        ));
    }
    clips.push(clip);
    Ok(())
}

fn parse_clip_header(line: &str) -> Result<ClipEntry, String> {
    // "## Clip 01 — span [172.01-199.50]  C:\Users\...\clip-01-172s.wav  [WORD-LOSS-FLAG]"
    let rest = line
        .strip_prefix("## Clip ")
        .ok_or_else(|| format!("malformed clip header: {}", line))?;
    let clip_number = rest
        .split(|c: char| c.is_whitespace() || c == '—')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if clip_number.is_empty() {
        return Err(format!("no clip number in header: {}", line));
    }

    // Audio path: the token containing '\' or '/' ending in .wav/.mp3
    let audio_path = rest
        .split_whitespace()
        .find(|t| t.ends_with(".wav") || t.ends_with(".mp3"))
        .map(PathBuf::from)
        .ok_or_else(|| format!("clip {} declares no audio file path", clip_number))?;

    Ok(ClipEntry {
        clip_number,
        audio_path,
        synth_rows: Vec::new(),
        ear_verdict: EarVerdict::Pass,
    })
}

fn parse_ear_verdict(line: &str) -> Result<EarVerdict, String> {
    // "### EAR RULING — Clip 03 (2026-10-06): FAIL (partial)" | ": PASS" | ": FAIL"
    let verdict_part = line
        .rsplit(':')
        .next()
        .unwrap_or("")
        .trim();
    if verdict_part.starts_with("PASS") {
        Ok(EarVerdict::Pass)
    } else if verdict_part.starts_with("FAIL (partial)") {
        Ok(EarVerdict::FailPartial)
    } else if verdict_part.starts_with("FAIL") {
        Ok(EarVerdict::Fail)
    } else {
        Err(format!("unrecognised EAR RULING verdict: {}", line))
    }
}

fn parse_synth_row(line: &str) -> Option<SynthRow> {
    // "  [  172.01-  199.50] 'Cynthia Wu' <<SYNTH: You need that for hybrid search anyway..."
    if !line.contains("<<SYNTH:") {
        return None;
    }
    let rest = line.trim_start_matches('[').trim_start();
    // "172.01-  199.50] 'Cynthia Wu' <<SYNTH: ..."
    let (span, after_span) = rest.split_once(']')?;
    let (start_s, end_s) = span.split_once('-')?;
    let start_secs: f64 = start_s.trim().parse().ok()?;
    let end_secs: f64 = end_s.trim().parse().ok()?;

    let after_span = after_span.trim_start();
    // "'Cynthia Wu' <<SYNTH: text..." — extract speaker between the first pair of single quotes
    let speaker_start = after_span.find("'")?;
    let after_first_quote = &after_span[speaker_start + 1..];
    let speaker_end = after_first_quote.find("'")?;
    let speaker = &after_first_quote[..speaker_end];
    let after_speaker = &after_first_quote[speaker_end + 1..];

    // synth_text starts after the closing quote and <<SYNTH: marker
    let (_, synth_text_raw) = after_speaker.split_once("<<SYNTH:")?;
    let text = synth_text_raw.trim().to_string();

    Some(SynthRow {
        speaker: speaker.to_string(),
        text,
        start_secs,
        end_secs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST_FIXTURE: &str = r#"
## Clip 01 — span [172.01-199.50]  C:\clips\clip-01-172s.wav  [WORD-LOSS-FLAG]
- parent source row ...dc1353 | census verdict=?
- BEFORE (old mixed rows):
  [  153.71-  179.05] One month to the work. So you have one month left.
- AFTER (new render, SYNTH = the two machine lines):
  [  130.73-  161.55] 'Cynthia Wu': it's a it's a given yeah i think it's it's two sprints.
  [  172.01-  199.50] 'Cynthia Wu' <<SYNTH: You need that for hybrid search anyway, right? Like who would have been working on...
  [  172.01-  199.50] 'Carlos Ruiz' <<SYNTH: Yeah, but that's not going to... Motors is on a completely different relevance logic.

### EAR RULING — Clip 01 (2026-10-06): PASS

## Clip 03 — span [1361.97-1388.43]  C:\clips\clip-03-1361s.wav  [WORD-LOSS-FLAG]
- BEFORE (old mixed rows):
  [  1349.73-  1376.11] The two tabs, plus removing the intermediate step.
- AFTER (new render, SYNTH = the two machine lines):
  [  1361.97-  1388.43] 'Speaker 2' <<SYNTH: yeah that one as well by the way just a small note for that.

### EAR RULING — Clip 03 (2026-10-06): FAIL (partial)
"#;

    #[test]
    fn parses_clips_with_synth_rows_and_verdicts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clips_manifest.md");
        std::fs::write(&path, MANIFEST_FIXTURE).unwrap();

        let clips = parse_manifest(&path).unwrap();
        assert_eq!(clips.len(), 2);

        let c1 = &clips[0];
        assert_eq!(c1.clip_number, "01");
        assert_eq!(c1.audio_path, PathBuf::from(r"C:\clips\clip-01-172s.wav"));
        assert_eq!(c1.ear_verdict, EarVerdict::Pass);
        assert_eq!(c1.synth_rows.len(), 2, "only <<SYNTH: rows, not the plain 'Cynthia Wu': row");
        assert_eq!(c1.synth_rows[0].speaker, "Cynthia Wu");
        assert!(c1.synth_rows[0].text.contains("You need that for hybrid search"));
        assert_eq!(c1.synth_rows[1].speaker, "Carlos Ruiz");

        let c3 = &clips[1];
        assert_eq!(c3.ear_verdict, EarVerdict::FailPartial);
        assert_eq!(c3.synth_rows[0].speaker, "Speaker 2");
    }

    #[test]
    fn fail_fast_on_clip_with_no_synth_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clips_manifest.md");
        std::fs::write(
            &path,
            "## Clip 09 — span [1.0-2.0]  C:\\clips\\clip-09.wav\n- BEFORE (old mixed rows):\n  [ 1.0- 2.0] nothing\n### EAR RULING — Clip 09 (2026-10-06): PASS\n",
        )
        .unwrap();

        let err = parse_manifest(&path).unwrap_err();
        assert!(err.contains("clip 09"), "error names the clip: {}", err);
        assert!(err.contains("no SYNTH rows"), "error states the gap: {}", err);
    }

    #[test]
    fn plain_after_rows_are_not_synth_rows() {
        let row = parse_synth_row("[ 130.73- 161.55] 'Cynthia Wu': it's a given yeah.");
        assert!(row.is_none(), "rows without <<SYNTH: are context, not expected transcript");
    }
}
