use std::path::PathBuf;
use app_lib::whisper_engine::transcribe_raw;
use log::info;
use std::fs;
use std::path::Path;

/// Generate synthetic speech audio (mirrors vad.rs:416 generate_test_audio_with_speech)
fn generate_speech(duration_seconds: f32, sample_rate: u32) -> Vec<f32> {
    let total_samples = (duration_seconds * sample_rate as f32) as usize;
    let mut samples = vec![0.0f32; total_samples];

    // Create speech-like patterns: bursts of sine waves with varying amplitude
    // Speech every 10 seconds for 5 seconds
    let speech_interval = 10.0; // seconds between speech starts
    let speech_duration = 5.0;  // seconds of speech

    for i in 0..total_samples {
        let time = i as f32 / sample_rate as f32;
        let cycle_time = time % speech_interval;

        // Speech occurs in the first `speech_duration` seconds of each cycle
        if cycle_time < speech_duration {
            // Generate speech-like signal: multiple frequencies with amplitude modulation
            let freq1 = 200.0 + (time * 50.0).sin() * 100.0; // Varying fundamental
            let freq2 = freq1 * 2.0; // Harmonic
            let freq3 = freq1 * 3.0; // Another harmonic

            let amplitude = 0.3 + 0.1 * (time * 5.0).sin(); // Amplitude modulation
            samples[i] = amplitude * (
                0.5 * (2.0 * std::f32::consts::PI * freq1 * time).sin() +
                0.3 * (2.0 * std::f32::consts::PI * freq2 * time).sin() +
                0.2 * (2.0 * std::f32::consts::PI * freq3 * time).sin()
            );
        }
        // else: silence (already 0.0)
    }

    samples
}

/// Attenuate audio to a specific dBFS level (linear gain)
fn scale_to_dbfs(audio: &[f32], target_rms_dbfs: f32) -> Vec<f32> {
    let current_rms_dbfs = rms_dbfs(audio);
    let gain = 10.0_f32.powf((target_rms_dbfs - current_rms_dbfs) / 20.0);
    audio.iter().map(|&x| x * gain).collect()
}

fn rms_dbfs(audio: &[f32]) -> f32 {
    if audio.is_empty() { return -120.0; }
    let sum_sq: f64 = audio.iter().map(|&x| (x as f64) * (x as f64)).sum();
    let rms = (sum_sq / audio.len() as f64).sqrt() as f32;
    20.0 * rms.log10()
}

#[test]
#[ignore]
fn test_whisper_qc_attenuation_sweep() {
    // Suppress whisper logging
    std::env::set_var("WHISPER_LOG_LEVEL", "1");

    // Model: large-v3-turbo q5_0 (the production model on this machine)
    let model_path = dirs::data_dir()
        .expect("no data dir")
        .join("com.meetily.ai/models/ggml-large-v3-turbo-q5_0.bin");
    if !model_path.exists() {
        eprintln!("SKIP: model not found at {}", model_path.display());
        return;
    }

    // 5 s of synthetic speech at 16 kHz (50% of 10s to speed up test)
    let original = generate_speech(5.0, 16000);
    println!("Original RMS: {:.1} dBFS over {:.1}s", rms_dbfs(&original), original.len() as f64 / 16000.0);

    // Sweep target RMS levels
    let target_levels_dbfs = [
        -10.0, -15.0, -20.0, -25.0, -30.0,
        -32.0, -34.0, -36.0, -38.0, -40.0, -45.0, -50.0,
    ];

    println!("\n=== Whisper QC attenuation sweep ===");
    println!("{:>8} | {:>10} | {}", "target dBFS", "measured", "transcript (first 80 chars)");

    for &target in &target_levels_dbfs {
        let mut audio = original.clone();
        scale_to_dbfs(&mut audio, target);
        let measured = rms_dbfs(&audio);

        let transcript = match transcribe_raw(&model_path, &audio, false) {
            Ok(t) => t,
            Err(e) => format!("ERROR: {e}"),
        };

        let preview: String = transcript.chars().take(80).collect();
        println!("{:>8} | {:>10} | {:>80}", target, measured, preview);
    }
}