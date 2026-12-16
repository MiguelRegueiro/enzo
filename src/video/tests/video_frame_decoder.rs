use std::{process::Command, sync::atomic::AtomicI32};

use super::*;

#[test]
fn native_decoder_rejects_an_undersized_frame_buffer() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let media =
        std::env::temp_dir().join(format!("enzo-frame-bounds-test-{}.mkv", std::process::id()));
    let status = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("color=size=16x16:duration=0.1:rate=1")
        .args(["-c:v", "ffv1"])
        .arg(&media)
        .status()
        .expect("ffmpeg should run");
    if !status.success() {
        return;
    }

    let mut decoder = NativeVideoDecoder::open(&media, 16, 16, 1.0, Default::default())
        .expect("video decoder should open");
    let mut short_frame = vec![0_u8; 16 * 16 * 3 - 1];
    let error = decoder
        .next_frame(
            &mut short_frame,
            f64::NAN,
            &AtomicI32::new(0),
            &AtomicI32::new(0),
            0,
        )
        .err()
        .expect("undersized output should be rejected");

    assert!(
        error
            .to_string()
            .contains("video frame buffer is too small")
    );
    drop(decoder);
    let _ = std::fs::remove_file(media);
}

#[test]
fn unsupported_codec_uses_software_and_survives_seeking_for_every_preference() {
    use crate::config::Acceleration::*;
    let media = std::env::temp_dir().join(format!("enzo-ffv1-fallback-{}.mkv", std::process::id()));
    if !Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x48:duration=2:rate=5",
            "-c:v",
            "ffv1",
        ])
        .arg(&media)
        .status()
        .is_ok_and(|s| s.success())
    {
        return;
    }
    let stop = AtomicI32::new(0);
    let mut reference = None;
    for mode in [Off, Auto, Vaapi, VideoToolbox, Nvdec] {
        let mut decoder = NativeVideoDecoder::open(&media, 64, 48, 5.0, mode).unwrap();
        let mut frame = vec![0; 64 * 48 * 3 + 4096];
        for seconds in [0, 1] {
            if seconds != 0 {
                decoder
                    .seek(Duration::from_secs(seconds), true, &stop)
                    .unwrap();
            }
            let status = decoder
                .next_frame(&mut frame, f64::NAN, &stop, &stop, 0)
                .unwrap();
            assert!(matches!(status,NativeFrame::Frame(pts) if (pts-seconds as f64).abs()<0.01));
            assert_eq!(decoder.backend(), "Software");
        }
        assert_eq!(reference.get_or_insert_with(|| frame.clone()), &frame);
    }
    std::fs::remove_file(media).unwrap();
}

#[test]
fn software_decoder_honors_bt709_matrix_and_range() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let path = std::env::temp_dir().join(format!("enzo-color-{}.mkv", std::process::id()));
    let stop = AtomicI32::new(0);
    // BT.709 RGB values for Y=100, Cb=90, Cr=180. Allow for scaler rounding.
    for (range, expected) in [("pc", [182u8, 83, 29]), ("tv", [191, 78, 18])] {
        let status = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &format!("nullsrc=s=32x32,geq=lum=100:cb=90:cr=180,setparams=colorspace=bt709:range={range}"),
                "-frames:v",
                "1",
                "-c:v",
                "ffv1",
                "-colorspace",
                "bt709",
                "-color_range",
                range,
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let mut decoder =
            NativeVideoDecoder::open(&path, 32, 32, 25.0, crate::config::Acceleration::Off)
                .unwrap();
        let mut frame = vec![0; 32 * 32 * 3 + 4096];
        assert!(matches!(
            decoder
                .next_frame(&mut frame, f64::NAN, &stop, &stop, 0)
                .unwrap(),
            NativeFrame::Frame(_)
        ));
        assert!(
            frame[..3]
                .iter()
                .zip(expected)
                .all(|(&value, want)| value.abs_diff(want) <= 3),
            "{range}: {:?}",
            &frame[..3]
        );
    }
    std::fs::remove_file(path).unwrap();
}
