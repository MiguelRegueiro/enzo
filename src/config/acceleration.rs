//! Decoder preferences shared by config, Settings and the native FFmpeg bridge.
use serde::Deserialize;

// Keep discriminants aligned with EnzoAcceleration in media.h.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
#[repr(i32)]
pub(crate) enum Acceleration {
    #[default]
    Auto = 0,
    Off = 1,
    Vaapi = 2,
    VideoToolbox = 3,
    Nvdec = 4,
}

impl Acceleration {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Off => "Off",
            Self::Vaapi => "VAAPI",
            Self::VideoToolbox => "VideoToolbox",
            Self::Nvdec => "NVDEC",
        }
    }

    pub(crate) fn cycle(self, direction: i32) -> Self {
        use crate::decoder_backend::backend_bindings::enzo_video_backend_supported;
        let choices = [
            Self::Auto,
            Self::Off,
            Self::Vaapi,
            Self::VideoToolbox,
            Self::Nvdec,
        ];
        let mut index = self as i32;
        loop {
            index = (index + direction.signum()).rem_euclid(choices.len() as i32);
            let mode = choices[index as usize];
            if direction == 0 || matches!(mode, Self::Auto | Self::Off)
                // Inspect FFmpeg's compiled device types without opening a GPU.
                || unsafe { enzo_video_backend_supported(index) != 0 }
            {
                return mode;
            }
        }
    }
}
