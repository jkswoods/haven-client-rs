//! Thin binding to the neural vocoder compiled into our *pinned*, bundled
//! opusic-sys 0.7.9. These are libopus-internal symbols. Review dnn/fargan.h,
//! dnn/lpcnet.h and dnn/lpcnet_private.h before updating that dependency.
//! No model files or pointers are accepted from the user or the network.
use std::ffi::{c_int, c_void};

pub(super) const SAMPLES: usize = 160;
pub(super) const BANDS: usize = 18;
pub(super) type Features = [f32; BANDS + 2];

unsafe extern "C" {
    fn lpcnet_encoder_get_size() -> c_int;
    fn lpcnet_encoder_init(state: *mut c_void) -> c_int;
    fn lpcnet_compute_single_frame_features(
        state: *mut c_void,
        input: *const i16,
        output: *mut f32,
        arch: c_int,
    ) -> c_int;
    fn fargan_init(state: *mut c_void);
    fn fargan_cont(state: *mut c_void, history: *const f32, features: *const f32);
    fn fargan_synthesize(state: *mut c_void, pcm: *mut f32, features: *const f32);
}

// Keep both opaque states at stable, SIMD-aligned addresses. They hold no
// owning pointers and only reference the library's static model weights.
#[repr(C, align(64))]
#[derive(Clone)]
struct Aligned([u8; 64]);

fn storage(size: c_int) -> Box<[Aligned]> {
    assert!(size > 0);
    vec![Aligned([0; 64]); (size as usize).div_ceil(64)].into_boxed_slice()
}

pub(super) struct Vocoder {
    encoder: Box<[Aligned]>,
    synthesis: Box<[Aligned]>,
    started: bool,
}

impl Default for Vocoder {
    fn default() -> Self {
        // SAFETY: The bundled DRED build embeds LPCNetPLCState including a
        // complete FARGANState in OpusDecoder. Its mono size is therefore a
        // conservative allocation bound, without mirroring private C layouts.
        // We initialise a standalone FARGANState at the start of that storage.
        unsafe {
            let mut encoder = storage(lpcnet_encoder_get_size());
            let mut synthesis = storage(opusic_sys::opus_decoder_get_size(1));
            assert_eq!(lpcnet_encoder_init(encoder.as_mut_ptr().cast()), 0);
            fargan_init(synthesis.as_mut_ptr().cast());
            Self {
                encoder,
                synthesis,
                started: false,
            }
        }
    }
}

impl Vocoder {
    pub(super) fn analyse(&mut self, mic: &[i16; SAMPLES]) -> Features {
        let mut out = [0.; 36];
        // SAFETY: One 160-sample 16 kHz frame, NB_TOTAL_FEATURES (36)
        // outputs. Architecture 0 selects the portable feature analyser.
        unsafe {
            lpcnet_compute_single_frame_features(
                self.encoder.as_mut_ptr().cast(),
                mic.as_ptr(),
                out.as_mut_ptr(),
                0,
            );
        }
        std::array::from_fn(|i| if out[i].is_finite() { out[i] } else { 0. })
    }

    pub(super) fn render(&mut self, mut features: Features) -> [f32; SAMPLES] {
        // The pitch embedding and feedback buffer require a finite period
        // in 32..=256. Features are in octaves relative to 176.78 Hz.
        for value in &mut features {
            *value = if value.is_finite() {
                value.clamp(-32., 32.)
            } else {
                0.
            };
        }
        features[BANDS] = features[BANDS].clamp(-1.49, 1.49);
        features[BANDS + 1] = features[BANDS + 1].clamp(-0.5, 0.5);
        let mut pcm = [0.; SAMPLES];
        let state = self.synthesis.as_mut_ptr().cast();
        // SAFETY: A private initialised state, five consecutive 20-element
        // frames and 320 samples to prime the network once, then exactly
        // one feature vector and space for 160 output samples per call.
        unsafe {
            if !self.started {
                fargan_cont(
                    state,
                    [0.; SAMPLES * 2].as_ptr(),
                    [features; 5].as_ptr().cast(),
                );
                self.started = true;
            }
            fargan_synthesize(state, pcm.as_mut_ptr(), features.as_ptr());
        }
        pcm
    }
}
