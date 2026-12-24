use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ids::UserId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VoiceSessionType {
    Publisher,
    Subscriber,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VoiceTrackSource {
    Microphone,
    Camera,
    ScreenVideo,
    ScreenAudio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VoiceVideoTrackKind {
    Camera,
    Screen,
}

impl From<VoiceVideoTrackKind> for VoiceTrackSource {
    fn from(kind: VoiceVideoTrackKind) -> Self {
        match kind {
            VoiceVideoTrackKind::Camera => Self::Camera,
            VoiceVideoTrackKind::Screen => Self::ScreenVideo,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VideoCodecPreference {
    #[default]
    #[serde(alias = "AUTO")]
    Vp8,
    H264,
    Vp9,
    Av1,
}

impl VideoCodecPreference {
    #[must_use]
    pub fn from_mime_type(mime_type: &str) -> Option<Self> {
        if mime_type.eq_ignore_ascii_case("video/VP8") {
            Some(Self::Vp8)
        } else if mime_type.eq_ignore_ascii_case("video/H264") {
            Some(Self::H264)
        } else if mime_type.eq_ignore_ascii_case("video/VP9") {
            Some(Self::Vp9)
        } else if mime_type.eq_ignore_ascii_case("video/AV1") {
            Some(Self::Av1)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn mime_type(&self) -> &'static str {
        match self {
            Self::Vp8 => "video/VP8",
            Self::H264 => "video/H264",
            Self::Vp9 => "video/VP9",
            Self::Av1 => "video/AV1",
        }
    }

    #[must_use]
    pub const fn display_name(&self) -> &'static str {
        match self {
            Self::Vp8 => "VP8 (Базовый)",
            Self::H264 => "H.264 (Аппаратный)",
            Self::Vp9 => "VP9 (Высокая четкость)",
            Self::Av1 => "AV1 (Максимальное сжатие)",
        }
    }

    #[must_use]
    pub const fn short_name(&self) -> &'static str {
        match self {
            Self::Vp8 => "VP8",
            Self::H264 => "H.264",
            Self::Vp9 => "VP9",
            Self::Av1 => "AV1",
        }
    }
}

/// Spatial layer tier reserved for future two-layer Simulcast (Stage 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SimulcastLayerTier {
    #[default]
    High,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VideoResolutionPreset {
    P480,
    P720,
    #[default]
    P1080,
    P1440,
    Source,
}

impl VideoResolutionPreset {
    #[must_use]
    pub const fn dimensions(self) -> Option<(u32, u32)> {
        match self {
            Self::P480 => Some((854, 480)),
            Self::P720 => Some((1280, 720)),
            Self::P1080 => Some((1920, 1080)),
            Self::P1440 => Some((2560, 1440)),
            Self::Source => None,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::P480 => "480p",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
            Self::Source => "Исходное",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VideoFpsPreset {
    Fps15,
    #[default]
    Fps30,
    Fps60,
}

impl VideoFpsPreset {
    #[must_use]
    pub const fn as_u16(self) -> u16 {
        match self {
            Self::Fps15 => 15,
            Self::Fps30 => 30,
            Self::Fps60 => 60,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VideoStreamQuality {
    pub resolution: VideoResolutionPreset,
    pub fps: VideoFpsPreset,
    pub max_bitrate_bps: u32,
}

impl VideoStreamQuality {
    #[must_use]
    pub const fn default_screen() -> Self {
        Self {
            resolution: VideoResolutionPreset::P1080,
            fps: VideoFpsPreset::Fps30,
            max_bitrate_bps: 4_500_000,
        }
    }

    #[must_use]
    pub const fn default_camera() -> Self {
        Self {
            resolution: VideoResolutionPreset::P720,
            fps: VideoFpsPreset::Fps30,
            max_bitrate_bps: 1_800_000,
        }
    }

    #[must_use]
    pub const fn recommended_bitrate_bps(
        kind: VoiceVideoTrackKind,
        resolution: VideoResolutionPreset,
        fps: VideoFpsPreset,
    ) -> u32 {
        match (kind, resolution, fps) {
            (VoiceVideoTrackKind::Screen, VideoResolutionPreset::P480, _) => 1_200_000,
            (VoiceVideoTrackKind::Screen, VideoResolutionPreset::P720, VideoFpsPreset::Fps60) => {
                4_000_000
            }
            (VoiceVideoTrackKind::Screen, VideoResolutionPreset::P720, _) => 2_500_000,
            (VoiceVideoTrackKind::Screen, VideoResolutionPreset::P1080, VideoFpsPreset::Fps60) => {
                8_000_000
            }
            (VoiceVideoTrackKind::Screen, VideoResolutionPreset::P1080, _) => 4_500_000,
            (VoiceVideoTrackKind::Screen, VideoResolutionPreset::P1440, _) => 12_000_000,
            (VoiceVideoTrackKind::Screen, VideoResolutionPreset::Source, _) => 15_000_000,
            (VoiceVideoTrackKind::Camera, VideoResolutionPreset::P480, _) => 800_000,
            (VoiceVideoTrackKind::Camera, VideoResolutionPreset::P720, VideoFpsPreset::Fps60) => {
                2_500_000
            }
            (VoiceVideoTrackKind::Camera, VideoResolutionPreset::P720, _) => 1_800_000,
            (VoiceVideoTrackKind::Camera, VideoResolutionPreset::P1080, VideoFpsPreset::Fps60) => {
                4_500_000
            }
            (VoiceVideoTrackKind::Camera, VideoResolutionPreset::P1440, VideoFpsPreset::Fps60) => {
                7_500_000
            }
            (VoiceVideoTrackKind::Camera, VideoResolutionPreset::P1440, _) => 5_500_000,
            (VoiceVideoTrackKind::Camera, _, _) => 3_000_000,
        }
    }
}

impl Default for VideoStreamQuality {
    fn default() -> Self {
        Self::default_screen()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoLayerMeta {
    #[serde(default)]
    pub tier: SimulcastLayerTier,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rid: Option<String>,
    pub width: u32,
    pub height: u32,
    pub fps: u16,
    pub max_bitrate_bps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedTrackMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mid: Option<String>,
    pub stream_id: String,
    pub track_id: String,
    pub source: VoiceTrackSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<VideoCodecPreference>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<VideoLayerMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscribedTrackMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mid: Option<String>,
    pub stream_id: String,
    pub track_id: String,
    pub producer_id: Uuid,
    pub source: VoiceTrackSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<VideoCodecPreference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<VideoStreamQuality>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CameraFacing {
    Front,
    Back,
    External,
    #[default]
    Unknown,
}

impl CameraFacing {
    #[must_use]
    pub const fn label_ru(self) -> &'static str {
        match self {
            Self::Front => "Фронтальная",
            Self::Back => "Основная",
            Self::External => "Внешняя",
            Self::Unknown => "Камера",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraDeviceInfo {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub facing: CameraFacing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_fps: Option<u16>,
}

impl CameraDeviceInfo {
    #[must_use]
    pub fn supports_resolution(&self, preset: VideoResolutionPreset) -> bool {
        let Some((mw, mh)) = self.max_width.zip(self.max_height) else {
            return matches!(
                preset,
                VideoResolutionPreset::P480
                    | VideoResolutionPreset::P720
                    | VideoResolutionPreset::P1080
            );
        };
        if mw == 0 || mh == 0 {
            return matches!(
                preset,
                VideoResolutionPreset::P480
                    | VideoResolutionPreset::P720
                    | VideoResolutionPreset::P1080
            );
        }
        let long_side = mw.max(mh);
        let short_side = mw.min(mh);
        match preset.dimensions() {
            Some((pw, ph)) => {
                if preset == VideoResolutionPreset::P480 {
                    true
                } else {
                    pw.max(ph) <= long_side && pw.min(ph) <= short_side
                }
            }
            None => false,
        }
    }

    #[must_use]
    pub fn supports_fps(&self, resolution: VideoResolutionPreset, fps: VideoFpsPreset) -> bool {
        if resolution == VideoResolutionPreset::P480 && fps == VideoFpsPreset::Fps60 {
            return false;
        }
        match self.max_fps {
            Some(max_f) if max_f > 0 => {
                let target = fps.as_u16();
                if target == 60 {
                    max_f >= 58
                } else {
                    target <= max_f.max(15)
                }
            }
            _ => true,
        }
    }

    #[must_use]
    pub fn available_camera_resolutions(&self) -> Vec<VideoResolutionPreset> {
        let mut list = vec![
            VideoResolutionPreset::P480,
            VideoResolutionPreset::P720,
            VideoResolutionPreset::P1080,
        ];
        if self.supports_resolution(VideoResolutionPreset::P1440) {
            list.push(VideoResolutionPreset::P1440);
        }
        list
    }

    #[must_use]
    pub fn clamp_quality(&self, quality: VideoStreamQuality) -> VideoStreamQuality {
        let candidates = [
            VideoResolutionPreset::P1440,
            VideoResolutionPreset::P1080,
            VideoResolutionPreset::P720,
            VideoResolutionPreset::P480,
        ];
        let max_supported = candidates
            .into_iter()
            .find(|&res| self.supports_resolution(res))
            .unwrap_or(VideoResolutionPreset::P480);

        let rank = |res: VideoResolutionPreset| match res {
            VideoResolutionPreset::P480 => 1,
            VideoResolutionPreset::P720 => 2,
            VideoResolutionPreset::P1080 => 3,
            VideoResolutionPreset::P1440 => 4,
            VideoResolutionPreset::Source => 5,
        };

        let resolution = if self.supports_resolution(quality.resolution) {
            quality.resolution
        } else if rank(quality.resolution) > rank(max_supported) {
            max_supported
        } else {
            VideoResolutionPreset::P480
        };

        let fps = if self.supports_fps(resolution, quality.fps) {
            quality.fps
        } else {
            VideoFpsPreset::Fps30
        };

        VideoStreamQuality {
            resolution,
            fps,
            max_bitrate_bps: VideoStreamQuality::recommended_bitrate_bps(
                VoiceVideoTrackKind::Camera,
                resolution,
                fps,
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CaptureTargetKind {
    Monitor,
    Window,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureTargetInfo {
    pub id: String,
    pub title: String,
    pub kind: CaptureTargetKind,
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_data_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeScreenStreamInfo {
    pub ws_port: u16,
    pub auth_token: String,
    pub width: u32,
    pub height: u32,
    pub fps: u16,
    pub has_audio: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MediaBackendCapability {
    /// Full native hardware audio, capture, encoding, and UDP SRTP engine.
    NativeFull,
    /// Native OS screen/window capture and process loopback audio feeding WebView WebRTC.
    NativeScreenCapture,
    /// Native audio/capture helpers available, WebView handles WebRTC transport fallback.
    FallbackWeb,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VoiceSignalData {
    Offer {
        session: VoiceSessionType,
        sdp: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen_stream_id: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        published_tracks: Vec<PublishedTrackMeta>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        subscribed_tracks: Vec<SubscribedTrackMeta>,
    },
    Answer {
        session: VoiceSessionType,
        sdp: String,
    },
    IceCandidate {
        session: VoiceSessionType,
        candidate: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sdp_mid: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sdp_mline_index: Option<u16>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VoiceParticipantView {
    pub user_id: UserId,
    pub username: String,
    pub is_muted: bool,
    pub is_deafened: bool,
    pub is_speaking: bool,
    #[serde(default)]
    pub is_camera_on: bool,
    #[serde(default)]
    pub is_screen_sharing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_quality: Option<VideoStreamQuality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_quality: Option<VideoStreamQuality>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IceServerConfig {
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

fn split_ice_url_parts(url: &str) -> Option<(&str, &str, &str)> {
    let trimmed = url.trim();
    let colon = trimmed.find(':')?;
    let scheme = &trimmed[..colon];
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "stun" | "stuns" | "turn" | "turns"
    ) {
        return None;
    }
    let after_scheme = &trimmed[colon + 1..];
    let host_end = if after_scheme.starts_with('[') {
        after_scheme.find(']')? + 1
    } else {
        after_scheme
            .find([':', '?', '/'])
            .unwrap_or(after_scheme.len())
    };
    let host = &after_scheme[..host_end];
    if host.is_empty() {
        return None;
    }
    let suffix = &after_scheme[host_end..];
    Some((&trimmed[..=colon], host, suffix))
}

fn is_non_routable_ice_host(host: &str) -> bool {
    let bare = host
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host.trim())
        .to_ascii_lowercase();
    if bare.is_empty()
        || bare == "localhost"
        || bare.ends_with(".localhost")
        || bare.ends_with(".internal")
        || bare.ends_with(".local")
    {
        return true;
    }
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.octets()[0] == 0
            }
            std::net::IpAddr::V6(v6) => {
                if let Some(mapped) = v6.to_ipv4_mapped() {
                    mapped.is_loopback()
                        || mapped.is_private()
                        || mapped.is_link_local()
                        || mapped.is_unspecified()
                        || mapped.octets()[0] == 0
                } else {
                    let s = v6.segments();
                    v6.is_loopback()
                        || v6.is_unspecified()
                        || (s[0] & 0xfe00) == 0xfc00
                        || (s[0] & 0xffc0) == 0xfe80
                }
            }
        };
    }
    false
}

fn is_loopback_ice_host(host: &str) -> bool {
    let bare = host
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host.trim())
        .to_ascii_lowercase();
    if bare == "localhost" || bare.ends_with(".localhost") {
        return true;
    }
    bare.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

/// Returns `true` only for `turns:` or `turn:...transport=tcp` URLs targeting a public/routable host.
#[must_use]
pub fn is_routable_proxy_turn_url(url: &str) -> bool {
    let Some((scheme_with_colon, host, suffix)) = split_ice_url_parts(url) else {
        return false;
    };
    let scheme = scheme_with_colon.trim_end_matches(':').to_ascii_lowercase();
    let is_tcp_turn = scheme == "turns"
        || (scheme == "turn" && suffix.to_ascii_lowercase().contains("transport=tcp"));
    is_tcp_turn && !is_non_routable_ice_host(host)
}

/// Replaces loopback ICE hosts (`127.0.0.1`, `localhost`, `[::1]`) with `override_host`,
/// preserving scheme, port, and query parameters.
#[must_use]
pub fn rewrite_loopback_ice_url(url: &str, override_host: &str) -> String {
    let ov = override_host.trim();
    if ov.is_empty() {
        return url.to_string();
    }
    let Some((scheme_with_colon, host, suffix)) = split_ice_url_parts(url) else {
        return url.to_string();
    };
    if !is_loopback_ice_host(host) {
        return url.to_string();
    }
    let formatted_override = if ov.contains(':') && !ov.starts_with('[') {
        format!("[{ov}]")
    } else {
        ov.to_string()
    };
    format!("{scheme_with_colon}{formatted_override}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_routable_proxy_turn_url() {
        assert!(is_routable_proxy_turn_url("turns:turn.example.com:5349"));
        assert!(is_routable_proxy_turn_url(
            "turn:turn.example.com:3478?transport=tcp"
        ));
        assert!(is_routable_proxy_turn_url(
            "TURN:203.0.113.10:3478?transport=TCP"
        ));
        assert!(!is_routable_proxy_turn_url(
            "turn:turn.example.com:3478?transport=udp"
        ));
        assert!(!is_routable_proxy_turn_url(
            "turn:127.0.0.1:3478?transport=tcp"
        ));
        assert!(!is_routable_proxy_turn_url("turns:127.0.0.1:5349"));
        assert!(!is_routable_proxy_turn_url(
            "turns:10.195.125.61:5349?transport=tcp"
        ));
        assert!(!is_routable_proxy_turn_url("turns:localhost:5349"));
        assert!(!is_routable_proxy_turn_url("turns:[::1]:5349"));
        assert!(!is_routable_proxy_turn_url("stun:stun.example.com:3478"));
        assert!(!is_routable_proxy_turn_url("turns::5349"));
    }

    #[test]
    fn test_rewrite_loopback_ice_url() {
        assert_eq!(
            rewrite_loopback_ice_url("stun:127.0.0.1:3478", "10.195.125.61"),
            "stun:10.195.125.61:3478"
        );
        assert_eq!(
            rewrite_loopback_ice_url("turn:127.0.0.1:3478?transport=tcp", "10.195.125.61"),
            "turn:10.195.125.61:3478?transport=tcp"
        );
        assert_eq!(
            rewrite_loopback_ice_url("turns:localhost:5349?transport=tcp", "10.195.125.61"),
            "turns:10.195.125.61:5349?transport=tcp"
        );
        assert_eq!(
            rewrite_loopback_ice_url("stun:[::1]:3478", "10.195.125.61"),
            "stun:10.195.125.61:3478"
        );
        assert_eq!(
            rewrite_loopback_ice_url("stun:127.0.0.1:3478", "fd00::1"),
            "stun:[fd00::1]:3478"
        );
        assert_eq!(
            rewrite_loopback_ice_url("turns:turn.example.com:5349", "10.195.125.61"),
            "turns:turn.example.com:5349"
        );
        assert_eq!(
            rewrite_loopback_ice_url("stun:127.0.0.1:3478", ""),
            "stun:127.0.0.1:3478"
        );
    }
}
