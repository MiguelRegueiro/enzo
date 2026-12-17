use std::{
    ffi::{CStr, CString},
    fs::File,
    io::{self, Write},
    os::fd::{FromRawFd, RawFd},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use base64::Engine as _;

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
static BASE64: std::sync::LazyLock<base64::engine::Simd> = std::sync::LazyLock::new(|| {
    base64::engine::Simd::standard(base64::engine::general_purpose::PAD)
});

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
use base64::engine::general_purpose::STANDARD as BASE64;

use super::{
    image_geometry::ImageArea,
    terminal_detection::{inside_tmux, is_ghostty, looks_like_kitty},
};

const KITTY_IMAGE_ID: u32 = 0x52_49_47; // "RIG", within the 24-bit foreground-color-safe range.
pub(crate) const KITTY_IMAGE_IDS: [u32; 2] = [KITTY_IMAGE_ID, KITTY_IMAGE_ID + 1];
pub(crate) const KITTY_PLACEMENT_ID: u32 = 1;
const KITTY_RAW_CHUNK_BYTES: usize = 3 * 4096 / 4;
const SHARED_MEMORY_CREATE_ATTEMPTS: usize = 16;
// Darwin limits POSIX shared-memory names to 31 bytes including the leading slash.
const SHARED_MEMORY_NAME_MAX_BYTES: usize = 31;
static SHARED_MEMORY_SERIAL: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct KittyFramePlacement {
    pub(crate) image_id: u32,
    pub(crate) placement_id: u32,
    pub(crate) z_index: i32,
    pub(crate) previous_image_id: Option<u32>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) area: ImageArea,
}

pub(crate) fn clear_screen_and_images(out: &mut impl Write) -> io::Result<()> {
    write_kitty_apc_bytes(out, clear_images_sequence().as_bytes())?;
    out.write_all(b"\x1b[2J\x1b[H")
}

fn clear_images_sequence() -> &'static str {
    "\x1b_Ga=d,d=A,q=2\x1b\\"
}

#[derive(Clone, Copy)]
pub(crate) enum PixelFormat {
    Rgb = 24,
    Rgba = 32,
}

// A terminal normally unlinks each name as soon as it opens the image.
// Bound outstanding uploads even if the terminal ignores them entirely.
const MAX_PENDING_UPLOADS: usize = 4;

#[derive(Default)]
pub(crate) struct KittyFrameWriter {
    sequence: Vec<u8>,
    pending: Vec<SharedMemoryFrame>,
    retry_at: Option<Instant>,
}

impl KittyFrameWriter {
    pub(crate) fn write_frame(
        &mut self,
        format: PixelFormat,
        out: &mut impl Write,
        placement: KittyFramePlacement,
        frame: &[u8],
    ) -> io::Result<()> {
        if shared_memory_preferred(out)
            && let Some(upload) = self.prepare_upload(frame, Instant::now())
        {
            write_kitty_shared_memory_image(
                format,
                out,
                placement,
                upload.name(),
                &mut self.sequence,
            )?;
            self.pending.push(upload);
            return Ok(());
        }
        write_kitty_direct_image(format, out, placement, frame, &mut self.sequence)
    }

    fn prepare_upload(&mut self, frame: &[u8], now: Instant) -> Option<SharedMemoryFrame> {
        if self.retry_at.is_some_and(|deadline| now < deadline) {
            return None;
        }
        if self.pending.len() >= MAX_PENDING_UPLOADS {
            self.pending.retain_mut(|upload| !upload.consumed());
        }
        if self.pending.len() < MAX_PENDING_UPLOADS
            && let Ok(upload) = SharedMemoryFrame::create(frame)
        {
            self.retry_at = None;
            return Some(upload);
        }
        // Avoid retrying a failed multi-megabyte write on every frame.
        self.retry_at = Some(now + Duration::from_secs(1));
        None
    }
}

fn shared_memory_preferred(out: &mut impl Write) -> bool {
    static USE_SHM: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *USE_SHM.get_or_init(|| {
        let remote = ["SSH_CONNECTION", "SSH_CLIENT", "MOSH_IP"]
            .iter()
            .any(|name| std::env::var_os(name).is_some());
        let term = std::env::var("TERM").unwrap_or_default();
        let program = std::env::var("TERM_PROGRAM").unwrap_or_default();
        if program.eq_ignore_ascii_case("kwi") {
            return false;
        }
        if is_ghostty(&term, &program) {
            return !remote && probe_shared_memory(out).unwrap_or(false);
        }
        is_shared_memory_preferred(inside_tmux(), looks_like_kitty(), remote)
    })
}

// A terminal in another sandbox may support the protocol but have a private
// /dev/shm. A quiet graphics query lets us check unlinking without consuming
// keyboard input or leaving a test image on screen.
fn probe_shared_memory(out: &mut impl Write) -> io::Result<bool> {
    let mut probe = SharedMemoryFrame::create(&[0; 3])?;
    let name = BASE64.encode(probe.name().to_bytes());
    let query = format!("\x1b_Ga=q,q=2,i={KITTY_IMAGE_ID},t=s,f=24,s=1,v=1;{name}\x1b\\");
    write_kitty_apc_bytes(out, query.as_bytes())?;
    out.flush()?;
    let deadline = Instant::now() + Duration::from_millis(50);
    loop {
        if probe.consumed() {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn is_shared_memory_preferred(
    inside_tmux: bool,
    looks_like_kitty: bool,
    has_remote_session_marker: bool,
) -> bool {
    !has_remote_session_marker && (inside_tmux || looks_like_kitty)
}

fn write_kitty_direct_image(
    format: PixelFormat,
    out: &mut impl Write,
    placement: KittyFramePlacement,
    frame: &[u8],
    sequence: &mut Vec<u8>,
) -> io::Result<()> {
    sequence.clear();
    write_kitty_cursor_position(sequence, placement)?;

    let mut offset = 0;
    let mut first = true;
    let mut encoded = [0_u8; 4096];
    while offset < frame.len() {
        let end = (offset + KITTY_RAW_CHUNK_BYTES).min(frame.len());
        let more = end < frame.len();
        let encoded_len = BASE64
            .encode_slice(&frame[offset..end], &mut encoded)
            .map_err(io::Error::other)?;
        if first {
            write!(
                sequence,
                "\x1b_Ga=T,q=2,f={},s={},v={},i={},p={},c={},r={},C=1,z={},m={};",
                format as u8,
                placement.width,
                placement.height,
                placement.image_id,
                placement.placement_id,
                placement.area.cols,
                placement.area.rows,
                placement.z_index,
                if more { 1 } else { 0 },
            )?;
            sequence.extend_from_slice(&encoded[..encoded_len]);
            sequence.extend_from_slice(b"\x1b\\");
            first = false;
        } else {
            write!(sequence, "\x1b_Gm={};", if more { 1 } else { 0 })?;
            sequence.extend_from_slice(&encoded[..encoded_len]);
            sequence.extend_from_slice(b"\x1b\\");
        }
        offset = end;
    }

    write_kitty_previous_image_delete(sequence, placement)?;
    write_kitty_apc_bytes(out, sequence)
}

fn write_kitty_shared_memory_image(
    format: PixelFormat,
    out: &mut impl Write,
    placement: KittyFramePlacement,
    shared_memory_name: &CStr,
    sequence: &mut Vec<u8>,
) -> io::Result<()> {
    sequence.clear();
    write_kitty_cursor_position(sequence, placement)?;
    write!(
        sequence,
        "\x1b_Ga=T,q=2,f={},t=s,s={},v={},i={},p={},c={},r={},C=1,z={};",
        format as u8,
        placement.width,
        placement.height,
        placement.image_id,
        placement.placement_id,
        placement.area.cols,
        placement.area.rows,
        placement.z_index,
    )?;
    sequence.extend_from_slice(BASE64.encode(shared_memory_name.to_bytes()).as_bytes());
    sequence.extend_from_slice(b"\x1b\\");
    write_kitty_previous_image_delete(sequence, placement)?;
    write_kitty_apc_bytes(out, sequence)
}

fn write_kitty_cursor_position(
    sequence: &mut impl Write,
    placement: KittyFramePlacement,
) -> io::Result<()> {
    write!(
        sequence,
        "\x1b[{};{}H",
        placement.area.y.saturating_add(1),
        placement.area.x.saturating_add(1)
    )
}

fn write_kitty_previous_image_delete(
    sequence: &mut impl Write,
    placement: KittyFramePlacement,
) -> io::Result<()> {
    if let Some(previous_image_id) = placement.previous_image_id
        && previous_image_id != placement.image_id
    {
        write!(sequence, "\x1b_Ga=d,d=I,q=2,i={previous_image_id}\x1b\\")?;
    }

    Ok(())
}

fn write_kitty_apc_bytes(out: &mut impl Write, sequence: &[u8]) -> io::Result<()> {
    if inside_tmux() {
        out.write_all(&wrap_kitty_apcs_for_tmux(sequence))
    } else {
        out.write_all(sequence)
    }
}

fn wrap_kitty_apcs_for_tmux(sequence: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(sequence.len() + sequence.len() / 4);
    let mut i = 0;
    while i < sequence.len() {
        if sequence.len() - i >= 3
            && &sequence[i..i + 3] == b"\x1b_G"
            && let Some(relative_end) = sequence[i + 3..].iter().position(|&byte| byte == 0x1b)
            && sequence.get(i + 3 + relative_end + 1) == Some(&b'\\')
        {
            let body_end = i + 3 + relative_end;
            wrap_sequence_for_tmux(&sequence[i..body_end + 2], &mut out);
            i = body_end + 2;
            continue;
        }
        out.push(sequence[i]);
        i += 1;
    }
    out
}

fn wrap_sequence_for_tmux(sequence: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(b"\x1bPtmux;");
    for &byte in sequence {
        if byte == 0x1b {
            out.extend_from_slice(b"\x1b\x1b");
        } else {
            out.push(byte);
        }
    }
    out.extend_from_slice(b"\x1b\\");
}

struct SharedMemoryFrame {
    name: CString,
    owned: bool,
}

impl SharedMemoryFrame {
    fn create(frame: &[u8]) -> io::Result<Self> {
        for _ in 0..SHARED_MEMORY_CREATE_ATTEMPTS {
            let serial = SHARED_MEMORY_SERIAL.fetch_add(1, Ordering::Relaxed);
            let name = shared_memory_name(std::process::id(), serial);
            let fd = unsafe {
                libc::shm_open(
                    name.as_ptr(),
                    libc::O_CREAT | libc::O_EXCL | libc::O_RDWR,
                    0o600,
                )
            };
            if fd < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::AlreadyExists {
                    continue;
                }
                return Err(error);
            }
            if let Err(error) = set_close_on_exec(fd) {
                unsafe {
                    libc::close(fd);
                    libc::shm_unlink(name.as_ptr());
                }
                return Err(error);
            }

            let shared_frame = Self { name, owned: true };
            let mut file = unsafe { File::from_raw_fd(fd) };
            file.set_len(frame.len() as u64)?;
            file.write_all(frame)?;
            return Ok(shared_frame);
        }

        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "failed to allocate a unique Kitty graphics shared-memory object",
        ))
    }

    fn name(&self) -> &CStr {
        &self.name
    }

    fn consumed(&mut self) -> bool {
        let fd = unsafe { libc::shm_open(self.name.as_ptr(), libc::O_RDONLY, 0) };
        if fd >= 0 {
            unsafe {
                libc::close(fd);
            }
        } else if io::Error::last_os_error().kind() == io::ErrorKind::NotFound {
            self.owned = false;
        }
        !self.owned
    }
}

fn shared_memory_name(process_id: u32, serial: u64) -> CString {
    // Hex keeps the name below Darwin's 31-byte limit even at the largest
    // practical process ID and serial number, while preserving uniqueness.
    let name = format!("/e{process_id:x}-{serial:x}");
    debug_assert!(name.len() <= SHARED_MEMORY_NAME_MAX_BYTES);
    CString::new(name).expect("shared memory name must not contain NUL bytes")
}

fn set_close_on_exec(fd: RawFd) -> io::Result<()> {
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl Drop for SharedMemoryFrame {
    fn drop(&mut self) {
        if self.owned {
            unsafe {
                libc::shm_unlink(self.name.as_ptr());
            }
        }
    }
}

pub(crate) fn clear_all_kitty_images(out: &mut impl Write) -> io::Result<()> {
    write_kitty_apc_bytes(out, clear_images_sequence().as_bytes())
}

#[cfg(test)]
#[path = "tests/kitty_graphics.rs"]
mod tests;
