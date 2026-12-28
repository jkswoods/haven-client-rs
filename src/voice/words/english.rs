//! Offline English keyword spotting. A call shares one model for all written
//! phrases. Decoder state belongs to a single uninterrupted stretch of mic audio.
mod tokens;
use super::Sensitivity;
use crate::voice::audio::{Block, FRAME, RATE};
use sherpa_onnx::{KeywordSpotter, KeywordSpotterConfig, OnlineStream};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
pub use tokens::normalize;

const MODEL_ERROR: &str = "Couldn’t start offline matching. Check disk space and try again.";
const ENCODER: &[u8] = include_bytes!("../../../assets/speech/encoder.onnx");
const DECODER: &[u8] = include_bytes!("../../../assets/speech/decoder.onnx");
const JOINER: &[u8] = include_bytes!("../../../assets/speech/joiner.onnx");

// The native library needs filenames. Stage only the embedded model weights,
// never a recording, transcript, phrase list or user-controlled filename.
fn stage(root: &Path, name: &str, bytes: &[u8]) -> io::Result<String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = root.join(name);
    let matches = || {
        fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
            && fs::read(&path).is_ok_and(|v| v == bytes)
    };
    if !matches() {
        fs::create_dir_all(root)?;
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let pending = root.join(format!(".{}-{seq}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&pending)?;
        let result = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(error) = result.and_then(|_| fs::rename(&pending, &path)) {
            let _ = fs::remove_file(&pending);
            if !matches() {
                return Err(error);
            }
        }
    }
    path.to_str()
        .map(str::to_owned)
        .ok_or(io::ErrorKind::InvalidInput.into())
}

fn keywords(phrases: &[(usize, &str, Sensitivity)]) -> Result<String, &'static str> {
    let mut lines = String::new();
    for &(id, phrase, sensitivity) in phrases {
        let text = normalize(phrase)?;
        let pieces = tokens::encode(&text).ok_or("Try a different English phrase.")?;
        let threshold = match sensitivity {
            Sensitivity::Strict => "0.30",
            Sensitivity::Balanced => "0.10",
            Sensitivity::More => "0.045",
        };
        lines.push_str(&format!("{pieces} :1.4 #{threshold} @haven{id}\n"));
    }
    if lines.is_empty() {
        return Err("Choose a phrase.");
    }
    Ok(lines)
}

// A live listener and a private test have independent caches. Starting or
// destroying their ONNX environments at the same time can collide on the
// process-wide logger. Only the native lifetime transitions need this lock.
static MODEL_LIFECYCLE: Mutex<()> = Mutex::new(());

struct Engine(Option<KeywordSpotter>);
impl Engine {
    fn load(config: &KeywordSpotterConfig) -> Result<Arc<Self>, &'static str> {
        let _guard = MODEL_LIFECYCLE.lock().map_err(|_| MODEL_ERROR)?;
        let engine = KeywordSpotter::create(config).ok_or(MODEL_ERROR)?;
        Ok(Arc::new(Self(Some(engine))))
    }
    fn spotter(&self) -> &KeywordSpotter {
        self.0.as_ref().expect("engine is present until drop")
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        let _guard = MODEL_LIFECYCLE.lock().unwrap_or_else(|e| e.into_inner());
        // Fields normally drop after the guard has gone out of scope.
        drop(self.0.take());
    }
}

struct Loaded {
    keywords: String,
    model: Arc<Engine>,
}

#[derive(Clone, Default)]
pub struct Model(Arc<Mutex<Option<Loaded>>>);
impl Model {
    /// Called off both the UI and audio threads. Keep the model warm during
    /// cooldown, but never share a decoder stream across listeners.
    pub(super) fn open(
        &self,
        phrases: &[(usize, &str, Sensitivity)],
    ) -> Result<Spotter, &'static str> {
        let keywords = keywords(phrases)?;
        let mut cached = self.0.lock().map_err(|_| MODEL_ERROR)?;
        if let Some(loaded) = cached.as_ref().filter(|v| v.keywords == keywords) {
            return Ok(Spotter::new(loaded.model.clone()));
        }
        let root = crate::configuration()
            .join("speech")
            .join("english-2024-01-01");
        let mut config = KeywordSpotterConfig {
            max_active_paths: 6,
            keywords_buf: Some(keywords.clone()),
            ..Default::default()
        };
        let files = &mut config.model_config.transducer;
        files.encoder = Some(stage(&root, "encoder.onnx", ENCODER).map_err(|_| MODEL_ERROR)?);
        files.decoder = Some(stage(&root, "decoder.onnx", DECODER).map_err(|_| MODEL_ERROR)?);
        files.joiner = Some(stage(&root, "joiner.onnx", JOINER).map_err(|_| MODEL_ERROR)?);
        config.model_config.tokens_buf = Some(tokens::TOKENS.as_bytes().to_vec());
        let model = Engine::load(&config)?;
        *cached = Some(Loaded {
            keywords,
            model: model.clone(),
        });
        Ok(Spotter::new(model))
    }
    pub fn test(
        &self,
        phrase: &str,
        sensitivity: Sensitivity,
        samples: &[f32],
    ) -> Result<bool, &'static str> {
        let mut decoder = self.open(&[(0, phrase, sensitivity)])?;
        let (blocks, tail) = samples.as_chunks::<FRAME>();
        for frame in blocks {
            if decoder.push(frame).is_some() {
                return Ok(true);
            }
        }
        let mut last = [0.; FRAME];
        last[..tail.len()].copy_from_slice(tail);
        // The user can finish manually, right at the end of a word.
        Ok(decoder.push(&last).is_some()
            || (0..SILENCE).any(|_| decoder.push(&[0.; FRAME]).is_some()))
    }
}

// Decimate 48 kHz to the model's 16 kHz. Preserve the filter tail across
// frames and clear it with every privacy reset. A windowed sinc removes
// high-frequency energy that would otherwise fold into the speech band.
const TAIL: usize = 42;
const INPUT_RATE: i32 = 16_000;
const STRIDE: usize = RATE as usize / INPUT_RATE as usize;
fn downsample(block: &Block, previous: &mut [f32; TAIL]) -> [f32; FRAME / STRIDE] {
    static FILTER: std::sync::LazyLock<[f32; TAIL + 1]> = std::sync::LazyLock::new(|| {
        use std::f32::consts::PI;
        let taps: [f32; TAIL + 1] = std::array::from_fn(|i| {
            let t = (i as f32 - TAIL as f32 / 2.) * PI;
            let sinc = if t == 0. { 0.30 } else { (0.30 * t).sin() / t };
            sinc * (0.54 - 0.46 * (2. * PI * i as f32 / TAIL as f32).cos())
        });
        let gain = taps.iter().sum::<f32>();
        taps.map(|v| v / gain)
    });
    let mut window = [0.; TAIL + FRAME];
    window[..TAIL].copy_from_slice(previous);
    window[TAIL..].copy_from_slice(block);
    previous.copy_from_slice(&window[FRAME..]);
    let filter = &*FILTER;
    std::array::from_fn(|i| {
        window[i * STRIDE..][..=TAIL]
            .iter()
            .zip(filter)
            .map(|(x, c)| x * c)
            .sum()
    })
}

const SILENCE: usize = 32;
pub(super) struct Spotter {
    stream: Option<OnlineStream>,
    model: Arc<Engine>,
    quiet: usize,
    frames: usize,
    previous: [f32; TAIL],
}
impl Spotter {
    fn new(model: Arc<Engine>) -> Self {
        Self {
            model,
            stream: None,
            quiet: 0,
            frames: 0,
            previous: [0.; TAIL],
        }
    }
    pub(super) fn reset(&mut self) {
        self.stream = None;
        self.quiet = 0;
        self.frames = 0;
        self.previous.fill(0.);
    }
    pub(super) fn push(&mut self, block: &Block) -> Option<usize> {
        if block.iter().any(|x| !x.is_finite()) {
            self.reset();
            return None;
        }
        // No model work on a closed gate after the last chunk has drained.
        if block.iter().all(|&x| x == 0.) {
            self.stream.as_ref()?;
            self.quiet += 1;
        } else {
            self.quiet = 0;
        }
        let model = self.model.spotter();
        let stream = self.stream.get_or_insert_with(|| {
            let stream = model.create_stream();
            // Give the model leading context even if PTT opened on a vowel.
            stream.accept_waveform(INPUT_RATE, &[0.; FRAME / STRIDE * 6]);
            stream
        });
        self.frames += 1;
        stream.accept_waveform(INPUT_RATE, &downsample(block, &mut self.previous));
        while model.is_ready(stream) {
            model.decode(stream);
            if let Some(id) = model
                .get_result(stream)
                .and_then(|r| r.keyword.strip_prefix("haven")?.parse::<usize>().ok())
            {
                self.reset();
                return Some(id);
            }
        }
        // Drop the native feature buffers after a pause. Also bound them on
        // microphones with a perpetually open gate and no quiet segments.
        if self.quiet >= SILENCE || self.frames >= 6000 {
            self.reset();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_private_and_live_matchers_keep_their_own_trigger_ids() {
        let pcm = crate::voice::words::tests::reference_sentence();
        let start = std::sync::Barrier::new(2);
        let detect = |id| {
            let model = Model::default();
            start.wait();
            let mut listener = model.open(&[(id, "light up", Sensitivity::More)]).unwrap();
            pcm.as_chunks::<FRAME>()
                .0
                .iter()
                .find_map(|block| listener.push(block))
        };
        std::thread::scope(|scope| {
            let private = scope.spawn(|| detect(0));
            let live = detect(3);
            assert_eq!(private.join().unwrap(), Some(0));
            assert_eq!(live, Some(3));
        });
    }

    #[test]
    fn downsampling_preserves_voice_and_rejects_aliasing() {
        let power = |hz: f32| {
            let pcm = std::array::from_fn(|i| {
                (i as f32 * std::f32::consts::TAU * hz / RATE as f32).sin()
            });
            let block = downsample(&pcm, &mut [0.; TAIL]);
            block[TAIL..].iter().map(|v| v * v).sum::<f32>()
        };
        assert!(power(1_000.) > 120.);
        assert!(power(12_000.) < 0.001);
    }
    #[test]
    fn only_the_embedded_bytes_can_be_reused() {
        let dir = crate::configuration().join("stage-test");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("sample"), b"not-this").unwrap();
        let path = stage(&dir, "sample", b"expected").unwrap();
        assert_eq!(fs::read(path).unwrap(), b"expected");
        assert!(keywords(&[(1, "good game @haven2", Sensitivity::More)]).is_err());
    }
}
