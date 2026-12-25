//! Optional decoder for systems without an MP4 adapter and for WebM.
//! Execute a fixed installed binary directly, with a fixed demuxer, one
//! permitted input protocol and no inherited credentials, file names or URLs.
use super::*;
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{ChildStdout, Command, Stdio},
    sync::{mpsc::SyncSender, Arc},
};

const MISSING: &str =
    "This format needs an installed FFmpeg and ffprobe. You can still save the file.";
const STALLED: &str = "The video decoder stopped responding.";
struct Pipe {
    out: ChildStdout,
    progress: SyncSender<bool>,
}
fn command(binary: &str) -> Result<Command, &'static str> {
    #[cfg(not(windows))]
    let dirs = ["/usr/bin", "/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from);
    #[cfg(windows)]
    let dirs = [
        PathBuf::from(std::env::var_os("ProgramFiles").ok_or(MISSING)?)
            .join("ffmpeg")
            .join("bin"),
    ];
    let path = dirs
        .into_iter()
        .map(|dir| dir.join(format!("{binary}{}", std::env::consts::EXE_SUFFIX)))
        .find(|f| f.is_absolute() && f.is_file())
        .ok_or(MISSING)?;
    let mut cmd = Command::new(path);
    cmd.env_clear().stderr(Stdio::null()).stdout(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        if let Some(root) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", root);
        }
    }
    Ok(cmd)
}

#[cfg(target_os = "linux")]
fn source(data: &[u8]) -> std::io::Result<Stdio> {
    use std::{
        fs::File,
        io::{Seek, SeekFrom},
        os::fd::FromRawFd,
    };
    unsafe extern "C" {
        fn memfd_create(name: *const std::ffi::c_char, flags: u32) -> i32;
    }
    // SAFETY: A static C string, MFD_CLOEXEC, and sole ownership of the
    // successful result. Only this child's stdin gets a seekable copy.
    let fd = unsafe { memfd_create(c"haven-video".as_ptr(), 1) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(data)?;
    file.seek(SeekFrom::Start(0))?;
    Ok(Stdio::from(file))
}

struct Input {
    bytes: Arc<Vec<u8>>,
    format: Format,
}
impl Input {
    fn spawn(&self, probe: bool, extra: &[&str]) -> Result<Pipe, &'static str> {
        let mut cmd = command(if probe { "ffprobe" } else { "ffmpeg" })?;
        let kind = match self.format {
            Format::Mp4 => "mov",
            Format::Matroska => "matroska",
            Format::Ogg => "ogg",
        };
        #[cfg(target_os = "linux")]
        let (stdin, protocol, input) = (source(&self.bytes).map_err(|_| UNSUPPORTED)?, "fd", "fd:");
        #[cfg(not(target_os = "linux"))]
        let (stdin, protocol, input) = (Stdio::piped(), "pipe", "pipe:0");
        cmd.stdin(stdin).args([
            "-v",
            "error",
            "-max_alloc",
            "67108864",
            "-protocol_whitelist",
            protocol,
            "-f",
            kind,
        ]);
        if !probe {
            cmd.args([
                "-nostdin",
                "-threads",
                "2",
                "-filter_threads",
                "1",
                "-max_pixels",
                "9437184",
            ]);
        }
        if self.format == Format::Mp4 {
            cmd.args(["-enable_drefs", "0", "-use_absolute_path", "0"]);
        }
        cmd.args(["-i", input]).args(extra);
        let mut child = cmd.spawn().map_err(|_| MISSING)?;
        #[cfg(not(target_os = "linux"))]
        if let Some(mut writer) = child.stdin.take() {
            let data = self.bytes.clone();
            std::thread::spawn(move || {
                let _ = writer.write_all(&data);
            });
        }
        let out = child.stdout.take().expect("piped stdout");
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        // Never hold a decoder stuck on malformed data. Pausing a video
        // suspends the read deadline and leaves at most one pipe full.
        std::thread::spawn(move || {
            let mut reading = false;
            loop {
                let signal = if reading {
                    rx.recv_timeout(Duration::from_secs(12)).ok()
                } else {
                    rx.recv().ok()
                };
                let Some(next) = signal else {
                    break;
                };
                reading = next;
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        Ok(Pipe { out, progress: tx })
    }
    fn inspect(&self) -> Result<Info, &'static str> {
        let mut proc = self.spawn(
            true,
            &[
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height:format=duration",
                "-of",
                "json",
            ],
        )?;
        proc.progress.send(true).map_err(|_| STALLED)?;
        let mut s = String::new();
        proc.out
            .by_ref()
            .take(8192)
            .read_to_string(&mut s)
            .map_err(|_| UNSUPPORTED)?;
        let v: Value = serde_json::from_str(&s).map_err(|_| UNSUPPORTED)?;
        let video = &v["streams"][0];
        let width = video["width"].as_u64().ok_or(UNSUPPORTED)?;
        let height = video["height"].as_u64().ok_or(UNSUPPORTED)?;
        if width == 0
            || height == 0
            || width > 4096
            || height > 4096
            || width * height > 4096 * 2304
        {
            return Err(UNSUPPORTED);
        }
        let duration = safe_duration(&v).ok_or(UNSUPPORTED)?;
        let scale = f64::min(1280. / width as f64, 720. / height as f64).min(1.);
        let dimension = |n: u64| ((n as f64 * scale) as usize).max(1);
        let info = Info {
            size: [dimension(width), dimension(height)],
            duration,
        };
        info.validate()?;
        Ok(info)
    }
    fn decode(&self, info: Info, position: f64) -> Result<Pipe, &'static str> {
        let [w, h] = info.size;
        let filter=format!("fps=24,scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,format=rgba");
        self.spawn(
            false,
            &[
                "-ss",
                &format!("{position:.6}"),
                "-t",
                "300",
                "-map",
                "0:v:0",
                "-an",
                "-sn",
                "-dn",
                "-vf",
                &filter,
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ],
        )
    }
}
fn safe_duration(v: &Value) -> Option<f64> {
    v["format"]["duration"].as_str()?.parse().ok()
}

pub(super) struct Decoder {
    input: Input,
    proc: Option<Pipe>,
    at: f64,
    pub info: Info,
}
impl Decoder {
    pub fn open(data: Arc<Vec<u8>>, format: Format) -> Result<Self, &'static str> {
        let input = Input {
            bytes: data,
            format,
        };
        let info = input.inspect()?;
        let proc = input.decode(info, 0.)?;
        Ok(Self {
            input,
            info,
            proc: Some(proc),
            at: 0.,
        })
    }
    pub fn seek(&mut self, at: f64) -> Result<(), &'static str> {
        self.proc = None;
        self.proc = Some(self.input.decode(self.info, at)?);
        self.at = at;
        Ok(())
    }
    pub fn next(&mut self) -> Result<Option<Frame>, &'static str> {
        if self.at >= self.info.duration {
            return Ok(None);
        }
        let proc = self.proc.as_mut().ok_or(STALLED)?;
        let mut pixels = self.info.pixels();
        let count = pixels.len() * 4;
        // SAFETY: Color32 is four bytes with no invalid bit patterns. This
        // exclusive slice covers exactly the initialized pixel allocation.
        let bytes =
            unsafe { std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), count) };
        proc.progress.send(true).map_err(|_| STALLED)?;
        let read = proc.out.read_exact(bytes);
        proc.progress.send(false).map_err(|_| STALLED)?;
        if read.is_err() {
            return if self.at > 0. && self.at + 0.2 >= self.info.duration {
                Ok(None)
            } else {
                Err(BAD_FRAME)
            };
        }
        let at = self.at;
        self.at += 1. / 24.;
        Ok(Some(Frame { at, pixels }))
    }
}
