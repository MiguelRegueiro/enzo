use std::io::Read;

use super::*;

#[test]
fn shared_memory_name_fits_darwin_limit() {
    let name = shared_memory_name(u32::MAX, u64::MAX);
    assert!(name.to_bytes().len() <= SHARED_MEMORY_NAME_MAX_BYTES);
}

fn shared_memory_frame_or_skip(frame: &[u8]) -> Option<SharedMemoryFrame> {
    match SharedMemoryFrame::create(frame) {
        Ok(frame) => Some(frame),
        // GitHub's macOS VMs have no POSIX shared-memory device. The runtime
        // falls back to direct Kitty transfer in this case.
        #[cfg(target_os = "macos")]
        Err(error) if error.raw_os_error() == Some(libc::ENXIO) => None,
        Err(error) => panic!("shared memory frame should be created: {error}"),
    }
}

#[test]
fn kitty_direct_frame_sequence_transmits_rgb_at_requested_area() {
    let frame = [0, 0, 0, 255, 255, 255];
    let area = ImageArea {
        x: 1,
        y: 2,
        cols: 3,
        rows: 4,
    };
    let mut out = Vec::new();
    let mut scratch = Vec::new();

    write_kitty_direct_image(
        PixelFormat::Rgb,
        &mut out,
        KittyFramePlacement {
            image_id: 7,
            placement_id: 9,
            z_index: 11,
            previous_image_id: None,
            width: 2,
            height: 1,
            area,
        },
        &frame,
        &mut scratch,
    )
    .expect("kitty frame should encode");

    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("\x1b[3;2H"));
    assert!(text.contains("a=T,q=2,f=24,s=2,v=1,i=7,p=9,c=3,r=4,C=1,z=11,m=0;"));
    assert!(text.contains("AAAA////"));
}

#[test]
fn kitty_direct_frame_sequence_chunks_large_frames() {
    let frame = vec![0xFF; KITTY_RAW_CHUNK_BYTES + 3];
    let placement = KittyFramePlacement {
        image_id: 7,
        placement_id: 9,
        z_index: 11,
        previous_image_id: None,
        width: 1,
        height: 1,
        area: ImageArea {
            x: 0,
            y: 0,
            cols: 1,
            rows: 1,
        },
    };
    let mut out = Vec::new();
    let mut scratch = Vec::new();

    write_kitty_direct_image(PixelFormat::Rgb, &mut out, placement, &frame, &mut scratch)
        .expect("kitty frame should encode");

    let text = String::from_utf8_lossy(&out);
    assert_eq!(text.matches("a=T,").count(), 1);
    assert_eq!(text.matches("\x1b_Gm=0;").count(), 1);
    assert!(text.contains("z=11,m=1;"));
}

#[test]
fn kitty_shared_memory_sequence_transmits_only_the_object_name() {
    let frame = [0, 1, 2, 3, 4, 5];
    let Some(shared_frame) = shared_memory_frame_or_skip(&frame) else {
        return;
    };
    let placement = KittyFramePlacement {
        image_id: 7,
        placement_id: 9,
        z_index: 11,
        previous_image_id: Some(6),
        width: 2,
        height: 1,
        area: ImageArea {
            x: 1,
            y: 2,
            cols: 3,
            rows: 4,
        },
    };
    let mut out = Vec::new();
    let mut scratch = Vec::new();

    write_kitty_shared_memory_image(
        PixelFormat::Rgb,
        &mut out,
        placement,
        shared_frame.name(),
        &mut scratch,
    )
    .expect("shared memory command should encode");

    let text = String::from_utf8_lossy(&out);
    let encoded_name = BASE64.encode(shared_frame.name().to_bytes());
    assert!(text.contains("a=T,q=2,f=24,t=s,s=2,v=1,i=7,p=9,c=3,r=4,C=1,z=11;"));
    assert!(text.contains(&encoded_name));
    assert!(!out.windows(frame.len()).any(|window| window == frame));
    assert!(text.contains("a=d,d=I,q=2,i=6"));
}

#[test]
fn shared_memory_frame_contains_the_frame_and_cleans_up_while_owned() {
    let frame = [0, 1, 2, 3, 4, 5];
    let Some(shared_frame) = shared_memory_frame_or_skip(&frame) else {
        return;
    };
    let name = shared_frame.name().to_owned();
    let fd = unsafe { libc::shm_open(name.as_ptr(), libc::O_RDONLY, 0) };
    assert!(fd >= 0, "shared memory frame should be reopenable");
    let mut file = unsafe { File::from_raw_fd(fd) };
    let mut stored_frame = Vec::new();
    file.read_to_end(&mut stored_frame)
        .expect("shared frame should be readable");
    assert_eq!(stored_frame, frame);

    drop(shared_frame);

    let fd = unsafe { libc::shm_open(name.as_ptr(), libc::O_RDONLY, 0) };
    assert_eq!(fd, -1, "owned shared memory frame should be unlinked");
}

#[test]
fn shared_memory_is_selected_for_local_kitty_or_tmux_sessions() {
    assert!(is_shared_memory_preferred(false, true, false));
    assert!(is_shared_memory_preferred(true, false, false));
    assert!(is_shared_memory_preferred(true, true, false));
    assert!(!is_shared_memory_preferred(false, false, false));
    assert!(!is_shared_memory_preferred(false, true, true));
    assert!(!is_shared_memory_preferred(true, false, true));
}

#[test]
fn ignored_shared_memory_query_falls_back_and_removes_probe() {
    if shared_memory_frame_or_skip(&[0; 3]).is_none() {
        return;
    }
    let mut output = Vec::new();
    assert!(!probe_shared_memory(&mut output).unwrap());
    let query = std::str::from_utf8(&output).unwrap();
    assert!(query.contains("a=q,q=2,"));
    let encoded = query
        .split_once(';')
        .unwrap()
        .1
        .split('\x1b')
        .next()
        .unwrap();
    let name = CString::new(BASE64.decode(encoded).unwrap()).unwrap();
    assert_eq!(
        unsafe { libc::shm_open(name.as_ptr(), libc::O_RDONLY, 0) },
        -1
    );
    assert_eq!(io::Error::last_os_error().kind(), io::ErrorKind::NotFound);
}

#[test]
fn ignored_uploads_are_bounded_and_cleaned_up_on_drop() {
    let Some(first) = shared_memory_frame_or_skip(&[0; 3]) else {
        return;
    };
    let mut writer = KittyFrameWriter::default();
    let now = Instant::now();
    writer.pending.push(first);
    for _ in 1..MAX_PENDING_UPLOADS {
        let upload = writer.prepare_upload(&[1; 3], now).unwrap();
        writer.pending.push(upload);
    }
    let names: Vec<_> = writer
        .pending
        .iter()
        .map(|frame| frame.name().to_owned())
        .collect();
    for second in 0..100 {
        assert!(
            writer
                .prepare_upload(&[2; 3], now + Duration::from_secs(second))
                .is_none()
        );
    }
    assert_eq!(writer.pending.len(), MAX_PENDING_UPLOADS);
    // A slow consumer must still be able to open the oldest image.
    assert_eq!(unsafe { libc::shm_unlink(names[0].as_ptr()) }, 0);
    assert!(
        writer
            .prepare_upload(&[3; 3], now + Duration::from_millis(99500))
            .is_none()
    );
    let next = writer
        .prepare_upload(&[4; 3], now + Duration::from_secs(100))
        .unwrap();
    writer.pending.push(next);
    assert_eq!(writer.pending.len(), MAX_PENDING_UPLOADS);
    drop(writer);
    for name in names {
        assert_eq!(
            unsafe { libc::shm_open(name.as_ptr(), libc::O_RDONLY, 0) },
            -1
        );
        assert_eq!(io::Error::last_os_error().kind(), io::ErrorKind::NotFound);
    }
}

#[test]
fn consumed_uploads_keep_using_shared_memory() {
    if shared_memory_frame_or_skip(&[0; 3]).is_none() {
        return;
    }
    let mut writer = KittyFrameWriter::default();
    let now = Instant::now();
    for _ in 0..3 * MAX_PENDING_UPLOADS {
        let upload = writer.prepare_upload(&[0; 3], now).unwrap();
        assert_eq!(unsafe { libc::shm_unlink(upload.name().as_ptr()) }, 0);
        writer.pending.push(upload);
        assert!(writer.pending.len() <= MAX_PENDING_UPLOADS);
    }
}
