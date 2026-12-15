//! Windows WASAPI Process Loopback capture for isolated application or system audio.

use std::collections::VecDeque;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

use tokio::sync::mpsc;
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat, initialize_mta};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;

use super::stream_server::encode_audio_packet;

const TARGET_SAMPLE_RATE: u32 = 48_000;
const TARGET_CHANNELS: u8 = 2;

pub struct WasapiLoopbackGuard {
    stop_flag: Arc<AtomicBool>,
    thread_handle: Option<std::thread::JoinHandle<()>>,
}

#[allow(unsafe_code)]
fn spawn_loopback_thread(
    app_pid: Option<u32>,
    stop_clone: Arc<AtomicBool>,
    audio_enabled: Arc<AtomicBool>,
    audio_tx: mpsc::Sender<Vec<u8>>,
    start_instant: Instant,
    init_tx: std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<std::thread::JoinHandle<()>, String> {
    std::thread::Builder::new()
        .name("gilvave-wasapi-loopback".to_string())
        .spawn(move || {
            let com_hr = initialize_mta();
            let com_owned = com_hr.is_ok();

            let result = run_loopback_worker(
                app_pid,
                &stop_clone,
                &audio_enabled,
                &audio_tx,
                start_instant,
                init_tx,
            );
            if let Err(err) = result {
                tracing::warn!(%err, "[MediaNative/WASAPI] Loopback worker exited");
            }

            if com_owned {
                // SAFETY: Balanced with successful `initialize_mta()` on this same thread,
                // after all WASAPI COM objects in `run_loopback_worker` have dropped.
                unsafe { wasapi::deinitialize() };
            }
        })
        .map_err(|err| format!("Failed to spawn WASAPI loopback thread: {err}"))
}

impl WasapiLoopbackGuard {
    /// Starts a WASAPI Process Loopback worker on Windows 10 21H2+ / Windows 11.
    ///
    /// When `app_pid` is `Some(pid)`, captures that application's process tree audio.
    /// When `app_pid` is `None` (monitor capture), excludes Gilvave's own process so voice
    /// participants never hear an echo of themselves.
    pub fn start(
        app_pid: Option<u32>,
        audio_enabled: Arc<AtomicBool>,
        audio_tx: mpsc::Sender<Vec<u8>>,
        start_instant: Instant,
    ) -> Result<Self, String> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let (init_tx, init_rx) = std::sync::mpsc::channel::<Result<(), String>>();

        let thread_handle = spawn_loopback_thread(
            app_pid,
            stop_clone,
            audio_enabled,
            audio_tx,
            start_instant,
            init_tx,
        )?;

        let init_res = init_rx
            .recv()
            .map_err(|_| "WASAPI loopback thread exited before initialization".to_string())?;
        if let Err(err) = init_res {
            let _ = thread_handle.join();
            return Err(err);
        }

        Ok(Self {
            stop_flag,
            thread_handle: Some(thread_handle),
        })
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.thread_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WasapiLoopbackGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(unsafe_code)]
fn run_loopback_worker(
    app_pid: Option<u32>,
    stop_flag: &AtomicBool,
    audio_enabled: &AtomicBool,
    audio_tx: &mpsc::Sender<Vec<u8>>,
    start_instant: Instant,
    init_tx: std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let (target_pid, include_tree) = match app_pid {
        Some(pid) => (pid, true),
        None => {
            // SAFETY: `GetCurrentProcessId` reads a process invariant without pointers.
            let self_pid = unsafe { GetCurrentProcessId() };
            (self_pid, false)
        }
    };

    let mut client = match AudioClient::new_application_loopback_client(target_pid, include_tree) {
        Ok(c) => c,
        Err(err) => {
            let msg = format!("Process loopback unavailable ({err})");
            let _ = init_tx.send(Err(msg.clone()));
            return Err(msg);
        }
    };

    let wave_fmt = WaveFormat::new(
        32,
        32,
        SampleType::Float,
        TARGET_SAMPLE_RATE as usize,
        usize::from(TARGET_CHANNELS),
        None,
    );
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: 200_000,
    };

    if let Err(err) = client.initialize_client(&wave_fmt, Direction::Capture, mode, None) {
        let msg = format!("WASAPI initialize_client failed: {err}");
        let _ = init_tx.send(Err(msg.clone()));
        return Err(msg);
    }

    let event_handle = match client.set_get_eventhandle() {
        Ok(h) => h,
        Err(err) => {
            let msg = format!("WASAPI set_get_eventhandle failed: {err}");
            let _ = init_tx.send(Err(msg.clone()));
            return Err(msg);
        }
    };

    let capture_client = match client.get_audiocaptureclient() {
        Ok(c) => c,
        Err(err) => {
            let msg = format!("WASAPI get_audiocaptureclient failed: {err}");
            let _ = init_tx.send(Err(msg.clone()));
            return Err(msg);
        }
    };

    if let Err(err) = client.start_stream() {
        let msg = format!("WASAPI start_stream failed: {err}");
        let _ = init_tx.send(Err(msg.clone()));
        return Err(msg);
    }

    let _ = init_tx.send(Ok(()));

    let bytes_per_frame = usize::from(TARGET_CHANNELS) * std::mem::size_of::<f32>();
    // Cap deque capacity at 100ms of audio (~38 KB) to avoid backlog accumulation.
    let max_chunk_bytes = (TARGET_SAMPLE_RATE as usize / 50) * bytes_per_frame; // 20ms = 960 frames
    let mut deque: VecDeque<u8> = VecDeque::with_capacity(max_chunk_bytes * 4);
    let mut scratch = Vec::with_capacity(max_chunk_bytes);

    while !stop_flag.load(Ordering::Acquire) {
        let _ = event_handle.wait_for_event(50);
        if stop_flag.load(Ordering::Acquire) {
            break;
        }

        loop {
            match capture_client.get_next_packet_size() {
                Ok(Some(0)) | Ok(None) => break,
                Ok(Some(_)) => {
                    if capture_client
                        .read_from_device_to_deque(&mut deque)
                        .is_err()
                    {
                        break;
                    }
                    if !audio_enabled.load(Ordering::Relaxed) {
                        deque.clear();
                        continue;
                    }
                    while deque.len() >= max_chunk_bytes {
                        scratch.clear();
                        for _ in 0..max_chunk_bytes {
                            if let Some(b) = deque.pop_front() {
                                scratch.push(b);
                            }
                        }
                        let ts_us =
                            u64::try_from(start_instant.elapsed().as_micros()).unwrap_or(u64::MAX);
                        let pkt = encode_audio_packet(
                            TARGET_CHANNELS,
                            TARGET_SAMPLE_RATE,
                            ts_us,
                            &scratch,
                        );
                        let _ = audio_tx.try_send(pkt);
                    }
                }
                Err(_) => break,
            }
        }
    }

    let _ = client.stop_stream();
    Ok(())
}
