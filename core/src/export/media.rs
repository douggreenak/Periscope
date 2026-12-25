//! Video, sound and subtitles, converted by FFmpeg: the one installed, or one
//! downloaded once the user has agreed to it.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{unsaved, List, Output, Progress, CANCELLED};
use crate::folder::{kind_of, MediaKind};
use crate::update::{fetch, Update};

pub(super) const VIDEO: List = &[
    ("mp4", "MP4"),
    ("mov", "QuickTime"),
    ("mkv", "Matroska"),
    ("webm", "WebM"),
    ("avi", "AVI"),
    ("wmv", "Windows Media"),
    ("m4v", "iTunes Video"),
    ("mpg", "MPEG"),
    ("ts", "MPEG Transport Stream"),
    ("flv", "Flash Video"),
    ("3gp", "3GP, for phones"),
    ("ogv", "Ogg Video"),
    ("vob", "DVD Video"),
    ("mxf", "MXF"),
    ("asf", "ASF"),
    ("gif", "GIF, no sound"),
    ("mp3", "MP3, sound only"),
    ("m4a", "AAC, sound only"),
    ("wav", "WAV, sound only"),
    ("flac", "FLAC, sound only"),
];

pub(super) const AUDIO: List = &[
    ("mp3", "MP3"),
    ("m4a", "AAC"),
    ("wav", "WAV"),
    ("flac", "FLAC, lossless"),
    ("ogg", "Ogg Vorbis"),
    ("opus", "Opus"),
    ("wma", "Windows Media Audio"),
    ("aiff", "AIFF"),
    ("aac", "AAC, bare"),
    ("ac3", "Dolby Digital"),
    ("caf", "Core Audio"),
    ("mka", "Matroska Audio"),
    ("wv", "WavPack, lossless"),
    ("tta", "True Audio, lossless"),
    ("au", "Sun Audio"),
];

pub(super) const SUBTITLES: List = &[
    ("srt", "SubRip"),
    ("vtt", "WebVTT"),
    ("ass", "Advanced SubStation"),
];

/// What a moving picture can also become.
pub(super) const MOVING: List = &[("mp4", "MP4"), ("webm", "WebM")];

/// FFmpeg 6.1.1, from the ffmpeg-static project: size and SHA-256 of each.
#[allow(dead_code)]
mod builds {
    pub const LINUX: (&str, u64, &str) = (
        "linux-x64",
        29354986,
        "bfe8a8fc511530457b528c48d77b5737527b504a3797a9bc4866aeca69c2dffa",
    );
    pub const LINUX_ARM: (&str, u64, &str) = (
        "linux-arm64",
        25568691,
        "754a678672298bc68156adff58aa7385a592c2b30b1d0ae8750c45c915c4bac0",
    );
    pub const MAC: (&str, u64, &str) = (
        "darwin-arm64",
        19246198,
        "8923876afa8db5585022d7860ec7e589af192f441c56793971276d450ed3bbfa",
    );
    pub const MAC_INTEL: (&str, u64, &str) = (
        "darwin-x64",
        25296431,
        "929b375c1182d956c51f7ac25e0b2b0411fb01f6f407aa15c9758efeb4242106",
    );
    pub const WINDOWS: (&str, u64, &str) = (
        "win32-x64",
        29581307,
        "8883a3dffbd0a16cf4ef95206ea05283f78908dbfb118f73c83f4951dcc06d77",
    );
}
const FROM: &str = "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-";
const VERSION: &str = "6.1.1";

fn build() -> Option<(&'static str, u64, &'static str)> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some(builds::WINDOWS)
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(builds::MAC)
    } else if cfg!(target_os = "macos") {
        Some(builds::MAC_INTEL)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(builds::LINUX)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(builds::LINUX_ARM)
    } else {
        None
    }
}

/// Where a downloaded FFmpeg is kept.
fn home() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(chosen) = set("PERISCOPE_TOOLS") {
        return Some(chosen.into());
    }
    let home = || set("HOME").map(PathBuf::from);
    Some(if cfg!(windows) {
        PathBuf::from(set("LOCALAPPDATA")?)
            .join("Periscope")
            .join("tools")
    } else if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support/Periscope/tools")
    } else {
        set("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(home()?.join(".local/share")))?
            .join("periscope/tools")
    })
}

fn kept() -> Option<PathBuf> {
    let name = format!("ffmpeg-{VERSION}{}", std::env::consts::EXE_SUFFIX);
    Some(home()?.join(name))
}

/// The installed FFmpeg, or the one downloaded before.
fn tool() -> Option<PathBuf> {
    let name = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap_or_default();
    // Mac apps are not told where Homebrew and MacPorts put things.
    let more = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];
    let ignore = std::env::var_os("PERISCOPE_TOOLS").is_some();
    std::env::split_paths(&path)
        .chain(more.iter().map(PathBuf::from))
        // Never the current folder, which may hold anything.
        .filter(|folder| folder.is_absolute() && !ignore)
        .map(|folder| folder.join(&name))
        .chain(kept())
        .find(|file| file.is_file())
}

/// Bytes to download before converting; `u64::MAX` if there is no way to.
pub(crate) fn to_download() -> u64 {
    if tool().is_some() {
        return 0;
    }
    match (build(), home()) {
        (Some((_, size, _)), Some(_)) => size,
        _ => u64::MAX,
    }
}

fn get_tool(progress: Progress) -> Result<PathBuf, String> {
    let (name, size, sha256) = build().ok_or("there is no FFmpeg for this computer")?;
    let place = kept().ok_or("there is nowhere to keep FFmpeg")?;
    let folder = place.parent().ok_or("there is nowhere to keep FFmpeg")?;
    fs::create_dir_all(folder).map_err(unsaved)?;
    let update = Update {
        version: VERSION.to_string(),
        url: format!("{FROM}{name}.gz"),
        size,
        sha256: sha256.to_string(),
    };
    // Two at once must not write to the same file.
    let own = |end: &str| folder.join(format!("ffmpeg-{}.{end}", std::process::id()));
    let (packed, whole) = (own("gz"), own("part"));
    let made = fetch(&update, &packed, &mut |done, total| {
        progress(done as f64 / total.max(1) as f64)
    })
    .and_then(|()| {
        let from = File::open(&packed).map_err(unsaved)?;
        let mut to = File::create(&whole).map_err(unsaved)?;
        std::io::copy(&mut flate2::read::GzDecoder::new(from), &mut to).map_err(unsaved)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            to.set_permissions(fs::Permissions::from_mode(0o755))
                .map_err(unsaved)?;
        }
        drop(to);
        fs::rename(&whole, &place).map_err(unsaved)
    });
    let _ = fs::remove_file(&packed);
    let _ = fs::remove_file(&whole);
    made.map(|()| place)
}

/// Whether making `id` from `path` is work for FFmpeg.
pub(super) fn needs_tool(path: &Path, id: &str) -> bool {
    match kind_of(path) {
        MediaKind::Video | MediaKind::Audio => true,
        MediaKind::Image => MOVING.iter().any(|(m, _)| *m == id),
        MediaKind::Text => SUBTITLES.iter().any(|(m, _)| *m == id),
        MediaKind::Folder => false,
    }
}

/// Whether the picture has more than one frame.
pub(super) fn moves(path: &Path, format: &str) -> bool {
    use image::AnimationDecoder;

    let Ok(file) = File::open(path) else {
        return false;
    };
    let file = BufReader::new(file);
    match format {
        "gif" => image::codecs::gif::GifDecoder::new(file)
            .is_ok_and(|d| d.into_frames().take(2).filter_map(Result::ok).count() > 1),
        "png" | "apng" => image::codecs::png::PngDecoder::new(file)
            .and_then(|d| d.is_apng())
            .unwrap_or(false),
        _ => false,
    }
}

#[derive(Debug, PartialEq)]
enum Kind {
    Video,
    Cover,
    Audio,
    Subtitle,
}

#[derive(Debug)]
struct Stream {
    index: usize,
    kind: Kind,
    codec: String,
    /// The rest of FFmpeg's line about it.
    about: String,
}

#[derive(Debug, Default)]
struct Probe {
    seconds: Option<f64>,
    streams: Vec<Stream>,
}

impl Probe {
    /// Reads what FFmpeg says of a file that it is only asked to look at.
    fn read(text: &str) -> Probe {
        let mut probe = Probe::default();
        for line in text.lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix("Duration: ") {
                let time = rest.split(',').next().unwrap_or_default();
                let fields: Option<Vec<f64>> = time.split(':').map(|f| f.parse().ok()).collect();
                if let Some([h, m, s]) = fields.as_deref() {
                    probe.seconds = Some(h * 3600.0 + m * 60.0 + s);
                }
            } else if let Some(rest) = line.strip_prefix("Stream #0:") {
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                let Ok(index) = rest[..digits].parse() else {
                    continue;
                };
                let found = [
                    (": Video: ", Kind::Video),
                    (": Audio: ", Kind::Audio),
                    (": Subtitle: ", Kind::Subtitle),
                ]
                .into_iter()
                .find_map(|(mark, kind)| Some((rest.split_once(mark)?.1, kind)));
                let Some((about, kind)) = found else {
                    continue;
                };
                let end = about.find([' ', ',']).unwrap_or(about.len());
                probe.streams.push(Stream {
                    index,
                    kind: if about.contains("(attached pic)") {
                        Kind::Cover
                    } else {
                        kind
                    },
                    codec: about[..end].to_string(),
                    about: about[end..].to_string(),
                });
            }
        }
        probe
    }
}

/// What a kind of file holds: the codecs taken over as they are, which loses
/// nothing and is quick, and how to encode the others.
struct Recipe {
    video: Option<(&'static [&'static str], &'static str)>,
    audio: Option<(&'static [&'static str], &'static str)>,
    /// The codec for subtitles that are text.
    subtitles: Option<&'static str>,
    /// Whether it takes more than one sound track.
    many: bool,
    end: &'static str,
}

const H264: &str = "-c:v libx264 -crf 20 -preset fast -pix_fmt yuv420p";
const EVEN: &str = "scale=trunc(iw/2)*2:trunc(ih/2)*2";
const AAC: &str = "-c:a aac -b:a 192k";
/// Frame rates that MPEG-2 has a number for.
const MPEG_RATES: [&str; 8] = ["23.98", "24", "25", "29.97", "30", "50", "59.94", "60"];

fn recipe(id: &str, deep: bool) -> Option<Recipe> {
    let any: &[&str] = &["*"];
    let base = Recipe {
        video: None,
        audio: None,
        subtitles: None,
        many: false,
        end: "",
    };
    let pcm = |plain, wide| if deep { wide } else { plain };
    Some(match id {
        "mp4" | "m4v" => Recipe {
            video: Some((&["h264", "hevc"], H264)),
            audio: Some((&["aac", "alac", "mp3", "ac3", "eac3"], AAC)),
            subtitles: Some("mov_text"),
            many: true,
            end: "-movflags +faststart -f mp4",
        },
        "mov" => Recipe {
            video: Some((&["h264", "hevc", "prores", "dnxhd", "mjpeg"], H264)),
            audio: Some((
                &["aac", "alac", "mp3", "ac3", "pcm_s16le", "pcm_s24le"],
                AAC,
            )),
            subtitles: Some("mov_text"),
            many: true,
            end: "-movflags +faststart",
        },
        "mkv" => Recipe {
            video: Some((any, H264)),
            audio: Some((any, AAC)),
            subtitles: Some("srt"),
            many: true,
            ..base
        },
        "webm" => Recipe {
            video: Some((
                &["vp8", "vp9", "av1"],
                "-c:v libvpx-vp9 -crf 31 -b:v 0 -row-mt 1 -deadline good -cpu-used 4",
            )),
            audio: Some((&["opus", "vorbis"], "-c:a libopus -b:a 160k")),
            subtitles: Some("webvtt"),
            many: true,
            ..base
        },
        "avi" => Recipe {
            video: Some((
                &["mpeg4", "msmpeg4v3", "mjpeg"],
                "-c:v mpeg4 -vtag XVID -q:v 3 -pix_fmt yuv420p",
            )),
            audio: Some((&["mp3", "ac3", "pcm_s16le"], "-c:a libmp3lame -q:a 2")),
            many: true,
            ..base
        },
        "wmv" | "asf" => Recipe {
            video: Some((
                &["wmv2", "wmv3", "vc1"],
                "-c:v wmv2 -q:v 3 -pix_fmt yuv420p",
            )),
            audio: Some((&["wmav2", "wmapro"], "-c:a wmav2 -b:a 192k -ac 2")),
            many: true,
            end: "-f asf",
            ..base
        },
        "mpg" => Recipe {
            video: Some((
                &["mpeg1video", "mpeg2video"],
                "-c:v mpeg2video -q:v 3 -maxrate 15M -bufsize 6M -pix_fmt yuv420p",
            )),
            audio: Some((&["mp2", "ac3"], "-c:a mp2 -b:a 256k -ac 2")),
            many: true,
            end: "-f mpeg",
            ..base
        },
        "vob" => Recipe {
            video: Some((
                &["mpeg2video"],
                "-c:v mpeg2video -q:v 3 -maxrate 9M -bufsize 1835k -pix_fmt yuv420p",
            )),
            audio: Some((&["ac3", "mp2"], "-c:a ac3 -b:a 384k -ar 48000")),
            many: true,
            end: "-f vob",
            ..base
        },
        "ts" => Recipe {
            video: Some((&["h264", "hevc", "mpeg2video"], H264)),
            audio: Some((&["aac", "ac3", "eac3", "mp2", "mp3"], AAC)),
            many: true,
            end: "-f mpegts",
            ..base
        },
        "flv" => Recipe {
            video: Some((&["h264", "flv1"], H264)),
            audio: Some((&["aac"], "-c:a aac -b:a 192k -ac 2 -ar 44100")),
            ..base
        },
        "3gp" => Recipe {
            video: Some((
                &["h263"],
                "-c:v libx264 -profile:v baseline -crf 23 -preset fast -pix_fmt yuv420p",
            )),
            audio: Some((&["amr_nb", "aac"], "-c:a aac -b:a 128k -ac 2")),
            ..base
        },
        "ogv" => Recipe {
            video: Some((&["theora"], "-c:v libtheora -q:v 8 -pix_fmt yuv420p")),
            audio: Some((&["vorbis", "opus", "flac"], "-c:a libvorbis -q:a 6")),
            many: true,
            end: "-f ogg",
            ..base
        },
        "mxf" => Recipe {
            video: Some((
                &["mpeg2video"],
                "-c:v mpeg2video -q:v 2 -maxrate 50M -bufsize 17M -pix_fmt yuv422p",
            )),
            audio: Some((&[], "-c:a pcm_s16le -ar 48000")),
            many: true,
            ..base
        },
        "gif" => Recipe {
            video: Some((&[], "-c:v gif -loop 0")),
            ..base
        },
        "mp3" => Recipe {
            audio: Some((&["mp3"], "-c:a libmp3lame -q:a 0 -id3v2_version 3")),
            ..base
        },
        "m4a" => Recipe {
            audio: Some((&["aac", "alac"], "-c:a aac -b:a 256k")),
            end: "-movflags +faststart -f ipod",
            ..base
        },
        "aac" => Recipe {
            audio: Some((&["aac"], "-c:a aac -b:a 256k")),
            end: "-f adts",
            ..base
        },
        "wav" => Recipe {
            audio: Some((&[], pcm("-c:a pcm_s16le", "-c:a pcm_s24le"))),
            end: "-rf64 auto",
            ..base
        },
        "flac" => Recipe {
            audio: Some((&["flac"], "-c:a flac")),
            ..base
        },
        "ogg" => Recipe {
            audio: Some((&["vorbis"], "-c:a libvorbis -q:a 7")),
            ..base
        },
        "opus" => Recipe {
            audio: Some((
                &["opus"],
                "-c:a libopus -b:a 192k -af aformat=channel_layouts=7.1|5.1|stereo|mono",
            )),
            ..base
        },
        "wma" => Recipe {
            audio: Some((&["wmav1", "wmav2", "wmapro"], "-c:a wmav2 -b:a 256k -ac 2")),
            end: "-f asf",
            ..base
        },
        "aiff" => Recipe {
            audio: Some((&[], pcm("-c:a pcm_s16be", "-c:a pcm_s24be"))),
            ..base
        },
        "caf" => Recipe {
            audio: Some((&["alac"], pcm("-c:a pcm_s16le", "-c:a pcm_s24le"))),
            ..base
        },
        "au" => Recipe {
            audio: Some((&[], "-c:a pcm_s16be")),
            ..base
        },
        "ac3" => Recipe {
            audio: Some((&["ac3"], "-c:a ac3 -b:a 448k")),
            ..base
        },
        "mka" => Recipe {
            audio: Some((any, "-c:a flac")),
            many: true,
            end: "-f matroska",
            ..base
        },
        "wv" => Recipe {
            audio: Some((&["wavpack"], "-c:a wavpack")),
            ..base
        },
        "tta" => Recipe {
            audio: Some((&["tta"], "-c:a tta")),
            ..base
        },
        _ => return None,
    })
}

/// What FFmpeg is told between the names of the two files. `copy` takes over
/// streams that fit as they are.
fn arguments(id: &str, probe: &Probe, copy: bool) -> Result<Vec<String>, String> {
    let of = |kind: Kind| probe.streams.iter().filter(move |s| s.kind == kind);
    let mut out: Vec<String> = Vec::new();
    let mut say = |words: &str| out.extend(words.split_whitespace().map(str::to_string));
    if SUBTITLES.iter().any(|(s, _)| *s == id) {
        return Ok(out);
    }
    let deep = of(Kind::Audio).next().is_some_and(|s| {
        ["24 bit", "s24", "s32", "flt", "dbl"]
            .iter()
            .any(|w| s.about.contains(w))
            && !["mp3", "aac", "vorbis", "opus", "ac3", "wmav2"].contains(&s.codec.as_str())
    });
    let recipe = recipe(id, deep).ok_or("this file cannot be saved in that format")?;
    // Few players show H.264 of the kinds meant for studios.
    let odd = |s: &Stream| {
        s.codec == "h264"
            && !["yuv420p,", "yuv420p(", "yuvj420p"]
                .iter()
                .any(|f| s.about.contains(f))
    };
    let fits =
        |list: &[&str], s: &Stream| copy && (list == ["*"] || list.contains(&&*s.codec) && !odd(s));

    let video = of(Kind::Video).next();
    match (&recipe.video, video) {
        (Some((list, encode)), Some(s)) => {
            say(&format!("-map 0:{}", s.index));
            if id == "gif" {
                // A palette to each frame: one for all would hold every frame
                // in memory until the last.
                say("-vf fps=12,scale=min(640\\,iw):-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=single[p];[b][p]paletteuse=new=1");
                say(encode);
            } else if fits(list, s) {
                say("-c:v copy");
                if s.codec == "hevc" && matches!(id, "mp4" | "m4v" | "mov") {
                    say("-tag:v hvc1");
                }
            } else {
                say(encode);
                say(&format!("-vf {EVEN}"));
                if id == "webm" {
                    // Room for the range of an HDR video, if it is one.
                    let deep = s.about.contains("bt2020");
                    say(if deep {
                        "-pix_fmt yuv420p10le"
                    } else {
                        "-pix_fmt yuv420p"
                    });
                }
                if encode.contains("mpeg2video") {
                    let rate = s.about.split(", ").find_map(|f| f.strip_suffix(" fps"));
                    if !rate.is_some_and(|r| MPEG_RATES.contains(&r)) {
                        say("-r 30");
                    }
                }
            }
        }
        (Some(_), None) => return Err("there are no moving pictures in this file".to_string()),
        (None, _) => {}
    }
    if let Some((list, encode)) = &recipe.audio {
        let tracks: Vec<&Stream> = of(Kind::Audio)
            .take(if recipe.many { usize::MAX } else { 1 })
            .collect();
        if tracks.is_empty() && recipe.video.is_none() {
            return Err("there is no sound in this file".to_string());
        }
        for s in &tracks {
            say(&format!("-map 0:{}", s.index));
        }
        if !tracks.is_empty() {
            let all = tracks.iter().all(|s| fits(list, s));
            say(if all { "-c:a copy" } else { encode });
            let rate = |s: &&Stream| {
                let rate = s.about.split(", ").find_map(|f| f.strip_suffix(" Hz"));
                rate.and_then(|r| r.parse::<u32>().ok())
            };
            if !all
                && encode.contains("wmav2")
                && tracks.iter().filter_map(rate).any(|r| r > 48_000)
            {
                say("-ar 48000");
            }
        }
        // The cover stays with the music.
        let cover = of(Kind::Cover).find(|s| ["mjpeg", "png"].contains(&&*s.codec));
        if let (true, "mp3" | "m4a" | "flac", Some(s)) = (copy, id, cover) {
            say(&format!(
                "-map 0:{} -c:v copy -disposition:v:0 attached_pic",
                s.index
            ));
        }
    }
    if let (true, Some(codec)) = (copy, recipe.subtitles) {
        let words = ["subrip", "ass", "ssa", "mov_text", "webvtt", "text"];
        let pictures = ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"];
        let mut n = 0;
        for s in of(Kind::Subtitle) {
            let how = if words.contains(&&*s.codec) {
                codec
            } else if id == "mkv" && pictures.contains(&&*s.codec) {
                "copy"
            } else {
                continue;
            };
            say(&format!("-map 0:{} -c:s:{n} {how}", s.index));
            n += 1;
        }
    }
    // Room to wait for a track that starts late.
    say("-max_muxing_queue_size 4096");
    say(recipe.end);
    Ok(out)
}

fn command(tool: &Path) -> Command {
    let mut command = Command::new(tool);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL: u32 = 0x4000;
        command.creation_flags(NO_WINDOW | BELOW_NORMAL);
    }
    command.args(["-hide_banner", "-nostdin"]);
    command
}

/// Marked as a file, so that no name is taken for an address or an option.
fn named(path: &Path) -> std::ffi::OsString {
    let mut name = std::ffi::OsString::from("file:");
    name.push(path);
    name
}

fn input(command: &mut Command, path: &Path) {
    // A playlist in disguise must not reach for the network.
    command
        .args(["-protocol_whitelist", "file,crypto,data", "-i"])
        .arg(named(path));
}

/// A picture out of a video, no larger than `max`, if FFmpeg is here already.
pub(crate) fn frame(path: &Path, max: u32) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::time::{Duration, Instant};
    let path = std::path::absolute(path).ok()?;
    let tool = tool()?;
    // The very beginning is often black, but some videos are over by then.
    ["1", "0"].iter().find_map(|start| {
        let mut run = command(&tool);
        run.args(["-v", "quiet", "-threads", "1", "-ss", start]);
        input(&mut run, &path);
        let size = format!("scale={max}:{max}:force_original_aspect_ratio=decrease,setsar=1");
        run.args(["-an", "-sn", "-dn", "-frames:v", "1", "-vf", &size])
            .args(["-f", "image2pipe", "-c:v", "png", "pipe:1"]);
        let mut child = run
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut pipe = child.stdout.take()?;
        let read = std::thread::spawn(move || {
            let mut data = Vec::new();
            pipe.read_to_end(&mut data).ok().map(|_| data)
        });
        // A damaged file must not hold up the other thumbnails for long.
        let begun = Instant::now();
        while matches!(child.try_wait(), Ok(None)) {
            if begun.elapsed() > Duration::from_secs(10) {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        read.join().ok()?.filter(|data| !data.is_empty())
    })
}

pub(crate) fn has_tool() -> bool {
    tool().is_some()
}

/// The bare pixels of the first `most` pictures of an HEVC stream.
pub(crate) fn unpack(stream: Vec<u8>, pixels: &str, most: usize) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut run = Command::new(tool()?);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut run, 0x0800_0000);
    let mut child = run
        .args(["-v", "quiet", "-f", "hevc", "-i", "pipe:0"])
        .args(["-frames:v", &most.to_string(), "-fps_mode", "passthrough"])
        .args(["-pix_fmt", pixels, "-f", "rawvideo", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut to = child.stdin.take()?;
    // Written from the side, as it answers before it has read everything.
    let fed = std::thread::spawn(move || {
        let _ = to.write_all(&stream);
    });
    let out = child.wait_with_output().ok()?;
    let _ = fed.join();
    Some(out.stdout).filter(|d| !d.is_empty())
}

/// A copy of a video or sound that every system can play, for one that this
/// system cannot. Kept for a few days in the cache. Blocks.
pub(crate) fn playable(path: &Path, progress: Progress) -> Result<PathBuf, String> {
    let meta = fs::metadata(path).map_err(unsaved)?;
    let folder = crate::disk::Store::user()
        .map_or_else(|| std::env::temp_dir().join("periscope"), |s| s.folder())
        .join("playable");
    crate::disk::create_private(&folder).map_err(unsaved)?;
    let name = crate::disk::name(path, meta.modified().ok(), meta.len());
    for end in ["mp4", "wav"] {
        let made = folder.join(format!("{name}.{end}"));
        if made.is_file() {
            return Ok(made);
        }
    }
    clear_out(&folder);

    let path = std::path::absolute(path).map_err(unsaved)?;
    let (tool, probe, start) = begin(&path, progress)?;
    let moving = probe.streams.iter().any(|s| s.kind == Kind::Video);
    let end = if moving { "mp4" } else { "wav" };
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let part = folder.join(format!(
        "{name}-{}-{}.part",
        std::process::id(),
        COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let ready = |mut arguments: Vec<String>| {
        for word in &mut arguments {
            match word.as_str() {
                "fast" => *word = "veryfast".to_string(),
                // Moves everything once more at the end, for the web's sake.
                "+faststart" => *word = "+disable_chpl".to_string(),
                _ => {}
            }
        }
        if !moving {
            arguments.extend(["-ar", "48000", "-ac", "2", "-f", "wav"].map(String::from));
        }
        arguments
    };
    let made = folder.join(format!("{name}.{end}"));
    let done = attempt(&tool, &path, end, &probe, &part, &ready, &mut |done| {
        progress(start + (1.0 - start) * done)
    })
    .and_then(|()| fs::rename(&part, &made).map_err(unsaved));
    let _ = fs::remove_file(&part);
    done.map(|()| made)
}

/// Old copies go after a few days, or when they take up a lot of room.
fn clear_out(folder: &Path) {
    const DAYS: u64 = 3;
    const ROOM: u64 = 8 << 30;
    let mut found: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            // Only what was put here.
            let ours = |x: &std::ffi::OsStr| x == "mp4" || x == "wav" || x == "part";
            e.path().extension().filter(|x| ours(x))?;
            Some((meta.modified().ok()?.elapsed().ok()?, meta.len(), e.path()))
        })
        .collect();
    found.sort();
    let mut total = 0;
    for (age, size, path) in found {
        total += size;
        if age.as_secs() > DAYS * 24 * 3600 || total > ROOM {
            let _ = fs::remove_file(path);
        }
    }
}

/// Gets FFmpeg if it is not here, and has it look at the file. Also returns how
/// much of the work that was.
fn begin(path: &Path, progress: Progress) -> Result<(PathBuf, Probe, f64), String> {
    let (tool, start) = match tool() {
        Some(tool) => (tool, 0.0),
        None => (get_tool(&mut |done| progress(done * 0.3))?, 0.3),
    };
    let mut look = command(&tool);
    input(&mut look, path);
    let said = look
        .output()
        .map_err(|e| format!("FFmpeg could not be started: {e}"))?;
    let probe = Probe::read(&String::from_utf8_lossy(&said.stderr));
    Ok((tool, probe, start))
}

pub(super) fn convert(
    path: &Path,
    id: &'static str,
    out: &mut Output,
    progress: Progress,
) -> Result<(), String> {
    let path = std::path::absolute(path).map_err(unsaved)?;
    let (tool, probe, start) = begin(&path, progress)?;
    let place = out.place("");
    attempt(&tool, &path, id, &probe, &place, &|a| a, &mut |done| {
        progress(start + (1.0 - start) * done)
    })
}

/// Converts with what fits taken over as it is, or else all of it encoded.
/// `adjust` has the last word on what FFmpeg is told.
fn attempt(
    tool: &Path,
    path: &Path,
    id: &str,
    probe: &Probe,
    place: &Path,
    adjust: &dyn Fn(Vec<String>) -> Vec<String>,
    progress: Progress,
) -> Result<(), String> {
    let mut first = None;
    // Not every stream that should fit as it is does.
    for copy in [true, false] {
        let arguments = adjust(arguments(id, probe, copy)?);
        let mut run = command(tool);
        run.args(["-v", "error", "-y", "-progress", "pipe:1", "-nostats"]);
        input(&mut run, path);
        run.args(arguments).arg(named(place));
        let mut report = |seconds: f64| {
            let done = probe.seconds.map_or(0.0, |all| seconds / all.max(0.001));
            progress(done.clamp(0.0, 1.0))
        };
        match follow(run, &mut report) {
            Ok(()) if fs::metadata(place).is_ok_and(|m| m.len() > 0) => return Ok(()),
            Ok(()) => first = first.or(Some("FFmpeg made an empty file".to_string())),
            Err(e) if e == CANCELLED => return Err(e),
            Err(e) => first = first.or(Some(e)),
        }
    }
    Err(first.unwrap_or_default())
}

/// Runs FFmpeg to its end. `report` gets the time in the file it has reached.
fn follow(mut run: Command, report: &mut dyn FnMut(f64) -> bool) -> Result<(), String> {
    let mut child = run
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg could not be started: {e}"))?;
    let (Some(stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err("FFmpeg could not be started".to_string());
    };
    // Read as it comes, or FFmpeg would stop once the pipe is full.
    let complaints = std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0; 4096];
        while let Ok(n @ 1..) = stderr.read(&mut buffer) {
            if kept.len() < 64 * 1024 {
                kept.extend(&buffer[..n]);
            }
        }
        String::from_utf8_lossy(&kept).into_owned()
    });
    let mut stopped = false;
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(time) = line.strip_prefix("out_time_us=") {
            // "N/A" until the first frame is out.
            let seconds = time.parse::<f64>().unwrap_or(0.0) / 1e6;
            if !report(seconds) {
                stopped = true;
                let _ = child.kill();
                break;
            }
        }
    }
    let status = child.wait().map_err(unsaved)?;
    let complaints = complaints.join().unwrap_or_default();
    if stopped {
        return Err(CANCELLED.to_string());
    }
    if status.success() {
        return Ok(());
    }
    let why = complaints
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("no reason given");
    Err(format!("FFmpeg could not convert it: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = "Input #0, matroska,webm, from 'a.mkv':
  Duration: 00:01:02.50, start: 0.000000, bitrate: 900 kb/s
  Stream #0:0[0x1](und): Video: h264 (High), yuv420p(tv, progressive), 1920x1080, 29.97 fps, 1k tbn (default)
  Stream #0:1(eng): Audio: dts (DTS), 48000 Hz, 5.1(side), fltp, 1536 kb/s
  Stream #0:2: Audio: aac (LC), 48000 Hz, stereo, fltp
  Stream #0:3(eng): Subtitle: hdmv_pgs_subtitle
  Stream #0:4(eng): Subtitle: subrip
  Stream #0:5: Video: mjpeg (Baseline), yuvj420p, 600x600, 90k tbr (attached pic)
At least one output file must be specified";

    #[test]
    fn takes_over_what_fits_and_encodes_the_rest() {
        let probe = Probe::read(SAID);
        assert_eq!(probe.seconds, Some(62.5));
        assert_eq!(probe.streams.len(), 6);
        assert_eq!(probe.streams[5].kind, Kind::Cover);

        let mp4 = arguments("mp4", &probe, true).unwrap().join(" ");
        assert!(mp4.starts_with("-map 0:0 -c:v copy -map 0:1 -map 0:2 -c:a aac"));
        assert!(mp4.contains("-map 0:4 -c:s:0 mov_text") && !mp4.contains("0:3"));
        let mkv = arguments("mkv", &probe, true).unwrap().join(" ");
        assert!(mkv.contains("-map 0:3 -c:s:0 copy -map 0:4 -c:s:1 srt"));
        let again = arguments("mp4", &probe, false).unwrap().join(" ");
        assert!(again.contains("libx264") && !again.contains("copy"));
        assert!(!arguments("mpg", &probe, true)
            .unwrap()
            .contains(&"-r".into()));
    }

    #[test]
    fn says_when_there_is_nothing_to_convert() {
        let silent = Probe::read("Stream #0:0: Video: h264, yuv420p, 15 fps");
        assert!(arguments("mp3", &silent, true).is_err());
        let mpg = arguments("mpg", &silent, true).unwrap().join(" ");
        assert!(mpg.contains("-r 30"));
        let sound = Probe::read("Stream #0:0: Audio: mp3, 44100 Hz, stereo, fltp");
        assert!(arguments("mp4", &sound, true).is_err());
    }
}
