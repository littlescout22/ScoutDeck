//! Linux has no Android-style application audio-focus grant. Observe PulseAudio
//! stream activity without changing global PipeWire policy or other applications.
use crate::AppState;
use serde_json::Value;
use std::sync::{atomic::Ordering, Arc};
use tokio::io::{AsyncBufReadExt, BufReader};

fn active_external(stream: &Value, own: Option<u32>) -> bool {
    if stream["corked"].as_bool() != Some(false) || stream["mute"].as_bool() == Some(true) {
        return false;
    }
    let properties = &stream["properties"];
    if own.is_some_and(|id| {
        properties["application.name"].as_str() == Some(format!("ScoutDeck-{id}").as_str())
    }) {
        return false;
    }
    if properties["application.process.id"]
        .as_str()
        .and_then(|v| v.parse::<u32>().ok())
        == own
        && own.is_some()
    {
        return false;
    }
    !matches!(
        properties["media.role"].as_str(),
        Some("event" | "notification" | "filter")
    )
}
async fn list(kind: &str) -> Option<Vec<Value>> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        tokio::process::Command::new("pactl")
            .args(["-f", "json", "list", kind])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}
pub fn start(state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let Ok(mut child) = tokio::process::Command::new("pactl")
            .arg("subscribe")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
        else {
            eprintln!("[audio_focus] pactl unavailable; external-stream policy inactive");
            return;
        };
        let Some(stdout) = child.stdout.take() else {
            return;
        };
        let mut lines = BufReader::new(stdout).lines();
        let mut previously_active = false;
        loop {
            if state.config.read().await.pause_on_external_audio {
                let own = Some(std::process::id());
                // A failed observation is not interpreted as regained focus.
                if let (Some(sinks), Some(recordings), Some(sources)) = (
                    list("sink-inputs").await,
                    list("source-outputs").await,
                    list("sources").await,
                ) {
                    let monitors: Vec<u64> = sources
                        .iter()
                        .filter(|s| s["name"].as_str().is_some_and(|s| s.ends_with(".monitor")))
                        .filter_map(|s| s["index"].as_u64())
                        .collect();
                    let active = sinks.iter().any(|s| active_external(s, own))
                        || recordings.iter().any(|s| {
                            active_external(s, own)
                                && !s["source"].as_u64().is_some_and(|i| monitors.contains(&i))
                        });
                    if active && !previously_active {
                        let snap = state.snapshot.read().await;
                        let generation = state.play_generation.load(Ordering::SeqCst);
                        let playing = snap.wants_playback;
                        drop(snap);
                        if playing {
                            let _ = crate::set_playback(&state, Some(false)).await;
                            state
                                .focus_pause_generation
                                .store(generation, Ordering::SeqCst);
                        }
                    } else if !active && previously_active {
                        let generation = state.focus_pause_generation.swap(0, Ordering::SeqCst);
                        if generation != 0
                            && state.play_generation.load(Ordering::SeqCst) == generation
                        {
                            let _ = crate::set_playback(&state, Some(true)).await;
                        }
                    }
                    previously_active = active;
                }
            } else {
                state.focus_pause_generation.store(0, Ordering::SeqCst);
                previously_active = false;
            }
            loop {
                match lines.next_line().await {
                    Ok(Some(line))
                        if line.contains("sink-input") || line.contains("source-output") =>
                    {
                        break
                    }
                    Ok(Some(_)) => {}
                    _ => return,
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });
}
#[cfg(test)]
mod tests {
    #[test]
    fn ignore_own_muted_and_notification_streams() {
        let s = serde_json::json!({"corked":false,"mute":false,"properties":{"application.process.id":"42"}});
        assert!(!super::active_external(&s, Some(42)));
        assert!(super::active_external(&s, Some(43)));
        assert!(!super::active_external(
            &serde_json::json!({"corked":false,"properties":{"application.name":"ScoutDeck-42"}}),
            Some(42)
        ));
        assert!(!super::active_external(
            &serde_json::json!({"corked":true}),
            Some(43)
        ));
        assert!(!super::active_external(
            &serde_json::json!({"corked":false,"properties":{"media.role":"notification"}}),
            Some(43)
        ));
    }
}
