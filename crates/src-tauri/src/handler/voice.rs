use gilvave_core::{
    dto::command::{CommandArgs, CommandResponse, CommandResult},
    error::{ErrorCode, ErrorInfo},
};
use tauri::State;

use crate::MediaEngineState;

pub(super) async fn handle_voice_command(
    command: CommandArgs,
    media: &State<'_, MediaEngineState>,
) -> CommandResult {
    match command {
        CommandArgs::VoiceGetCapabilities => {
            CommandResult::Ok(CommandResponse::VoiceCapabilities(media.0.capability()))
        }
        CommandArgs::VoiceListCaptureTargets => {
            let engine = std::sync::Arc::clone(&media.0);
            match tokio::task::spawn_blocking(move || engine.list_capture_targets()).await {
                Ok(Ok(targets)) => CommandResult::Ok(CommandResponse::VoiceCaptureTargets(targets)),
                Ok(Err(err)) => CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    err.to_string(),
                )),
                Err(err) => CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    format!("Capture target enumeration failed: {err}"),
                )),
            }
        }
        CommandArgs::VoiceConnect {
            channel_id,
            ice_servers,
            muted,
            deafened,
        } => {
            media.0.set_muted(muted);
            media.0.set_deafened(deafened);
            match media.0.connect(channel_id, ice_servers) {
                Ok(()) => CommandResult::Ok(CommandResponse::VoiceAck),
                Err(err) => CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    err.to_string(),
                )),
            }
        }
        CommandArgs::VoiceDisconnect => {
            media.0.disconnect();
            CommandResult::Ok(CommandResponse::VoiceAck)
        }
        CommandArgs::VoiceHandleSignal { channel_id, signal } => {
            match media.0.handle_signal(channel_id, signal) {
                Ok(()) => CommandResult::Ok(CommandResponse::VoiceAck),
                Err(err) => CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    err.to_string(),
                )),
            }
        }
        CommandArgs::VoiceSetMuted { muted } => {
            media.0.set_muted(muted);
            CommandResult::Ok(CommandResponse::VoiceAck)
        }
        CommandArgs::VoiceSetDeafened { deafened } => {
            media.0.set_deafened(deafened);
            CommandResult::Ok(CommandResponse::VoiceAck)
        }
        CommandArgs::VoiceSetRemoteVolume { user_id, volume } => {
            media.0.set_participant_volume(user_id, volume);
            CommandResult::Ok(CommandResponse::VoiceAck)
        }
        CommandArgs::VoiceSetCamera { enabled, codec, .. } => {
            media.0.set_video_codec(codec);
            match media.0.toggle_camera(enabled) {
                Ok(()) => CommandResult::Ok(CommandResponse::VoiceAck),
                Err(err) => CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    err.to_string(),
                )),
            }
        }
        CommandArgs::VoiceStartScreenShare {
            target_id,
            include_audio,
            codec,
            quality,
        } => {
            media.0.set_video_codec(codec);
            let engine = std::sync::Arc::clone(&media.0);
            match tokio::task::spawn_blocking(move || {
                engine.start_screen_share(target_id, include_audio, Some(quality))
            })
            .await
            {
                Ok(Ok(info)) => CommandResult::Ok(CommandResponse::VoiceNativeScreenStarted(info)),
                Ok(Err(err)) => CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    err.to_string(),
                )),
                Err(err) => CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    format!("Native screen share task failed: {err}"),
                )),
            }
        }
        CommandArgs::VoiceStopScreenShare => {
            let engine = std::sync::Arc::clone(&media.0);
            let _ = tokio::task::spawn_blocking(move || engine.stop_screen_share()).await;
            CommandResult::Ok(CommandResponse::VoiceAck)
        }
        CommandArgs::VoiceSetScreenAudio { enabled } => {
            media.0.set_screen_audio(enabled);
            CommandResult::Ok(CommandResponse::VoiceAck)
        }
        CommandArgs::VoiceSetCodec { codec } => {
            media.0.set_video_codec(codec);
            CommandResult::Ok(CommandResponse::VoiceAck)
        }
        CommandArgs::VoiceSetStreamQuality {
            track_kind,
            quality,
        } => match media.0.set_stream_quality(track_kind, quality) {
            Ok(()) => CommandResult::Ok(CommandResponse::VoiceAck),
            Err(err) => CommandResult::Error(ErrorInfo::from_code(
                ErrorCode::CommandExecutionFailed,
                err.to_string(),
            )),
        },
        CommandArgs::VoiceIceRestart => CommandResult::Ok(CommandResponse::VoiceAck),
        _ => unreachable!("non-voice command routed to handle_voice_command"),
    }
}
