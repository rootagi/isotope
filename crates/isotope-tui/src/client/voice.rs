use std::f32::consts::PI;

pub fn simulate_audio_capture() -> Vec<i16> {
    let sample_rate = 48000;
    let frequency = 440.0;
    let duration_ms = 60;
    let num_samples = (sample_rate * duration_ms / 1000) as usize;

    (0..num_samples)
        .map(|i| (i as f32 * frequency * 2.0 * PI / sample_rate as f32).sin() * 3000.0)
        .map(|x| x as i16)
        .collect()
}

/// Encode simulated PCM voice samples into a compact wire frame.
/// Uses `audiopus` when compiled with `--features voice-opus`, or a compact
/// 8-bit mu-law-style downsampled pure-Rust fallback by default (zero C/autotools deps).
pub fn encode_voice_frame(pcm: &[i16]) -> Result<Vec<u8>, String> {
    #[cfg(feature = "voice-opus")]
    {
        use audiopus::{coder::Encoder as OpusEncoder, Application, Channels, SampleRate};
        let encoder = OpusEncoder::new(SampleRate::Hz48000, Channels::Mono, Application::Voip)
            .map_err(|e| format!("{:?}", e))?;
        let mut output = [0u8; 256];
        let len = encoder
            .encode(pcm, &mut output)
            .map_err(|e| format!("{:?}", e))?;
        Ok(output[..len].to_vec())
    }
    #[cfg(not(feature = "voice-opus"))]
    {
        // Downsample 48kHz -> 8kHz (6:1) into 8-bit signed PCM (~480 bytes for 60ms)
        let encoded: Vec<u8> = pcm
            .iter()
            .step_by(6)
            .map(|&s| ((s >> 8) as i8) as u8)
            .collect();
        Ok(encoded)
    }
}

/// Decode a wire voice frame back into PCM samples, returning the decoded sample count.
pub fn decode_voice_frame(data: &[u8]) -> Result<usize, String> {
    #[cfg(feature = "voice-opus")]
    {
        use audiopus::{coder::Decoder as OpusDecoder, Channels, SampleRate};
        let mut decoder = OpusDecoder::new(SampleRate::Hz48000, Channels::Mono)
            .map_err(|e| format!("{:?}", e))?;
        let mut output = [0i16; 5760];
        let len = decoder
            .decode(Some(data), &mut output[..], false)
            .map_err(|e| format!("{:?}", e))?;
        Ok(len)
    }
    #[cfg(not(feature = "voice-opus"))]
    {
        Ok(data.len() * 6)
    }
}
