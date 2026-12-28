use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct YtPerfSpan {
    pub request_id: String,
    pub video_id: String,
    pub play_gen: u64,
    pub click_at: Instant,
    pub search_resolve_ms: i64,
    pub stream_url_ms: i64,
    pub dns_tls_ms: i64,
    pub ttfb_ms: i64,
    pub load_ms: i64,
    pub audio_start_ms: i64,
    pub cache_hit: bool,
    pub retry_count: u32,
    pub http_status: i32,
    pub mode: String,
    pub profile: String,
    pub error_reason: String,
    pub emitted: bool,
}

impl YtPerfSpan {
    pub fn format_summary(&self) -> String {
        let mut line = format!(
            "YT_PERF request_id={} video_id={} mode={} profile={} cache_hit={} retry_count={} http_status={} search_resolve_ms={} stream_url_ms={} player_headers_ms={} probe_ms={} audio_start_ms={} load_ms={} mpv_start_ms={} generation={}",
            self.request_id,
            self.video_id,
            self.mode,
            self.profile,
            self.cache_hit,
            self.retry_count,
            self.http_status,
            self.search_resolve_ms,
            self.stream_url_ms,
            self.dns_tls_ms,
            self.ttfb_ms,
            self.audio_start_ms,
            self.load_ms,
            if self.load_ms >= 0 && self.audio_start_ms >= self.load_ms {
                self.audio_start_ms - self.load_ms
            } else { -1 },
            self.play_gen
        );
        if !self.error_reason.is_empty() {
            let clean: String = self
                .error_reason
                .replace('\n', " ")
                .replace('"', "'")
                .chars()
                .take(120)
                .collect();
            line.push_str(&format!(" error_reason=\"{clean}\""));
        }
        line
    }
}

static SEQ: AtomicU64 = AtomicU64::new(1);
static LAST_SEARCH_RESOLVE_MS: AtomicI64 = AtomicI64::new(-1);
static ACTIVE_SPAN: OnceLock<Mutex<Option<YtPerfSpan>>> = OnceLock::new();

fn store() -> &'static Mutex<Option<YtPerfSpan>> {
    ACTIVE_SPAN.get_or_init(|| Mutex::new(None))
}

pub fn record_search_ms(ms: i64) {
    if ms >= 0 {
        LAST_SEARCH_RESOLVE_MS.store(ms, Ordering::Relaxed);
    }
}

pub fn start(video_id: &str, play_gen: u64) -> String {
    let id = format!("yt-{:04}", SEQ.fetch_add(1, Ordering::Relaxed));
    let span = YtPerfSpan {
        request_id: id.clone(),
        video_id: video_id.to_string(),
        play_gen,
        click_at: Instant::now(),
        search_resolve_ms: LAST_SEARCH_RESOLVE_MS.swap(-1, Ordering::Relaxed),
        stream_url_ms: -1,
        dns_tls_ms: -1,
        ttfb_ms: -1,
        load_ms: -1,
        audio_start_ms: -1,
        cache_hit: false,
        retry_count: 0,
        http_status: -1,
        mode: "unknown".to_string(),
        profile: "none".to_string(),
        error_reason: String::new(),
        emitted: false,
    };
    if let Ok(mut guard) = store().lock() {
        *guard = Some(span);
    }
    id
}

pub fn update_for_gen(play_gen: u64, f: impl FnOnce(&mut YtPerfSpan)) {
    if let Ok(mut guard) = store().lock() {
        if let Some(span) = guard.as_mut() {
            if span.play_gen == play_gen && !span.emitted {
                f(span);
            }
        }
    }
}

pub fn mark_stream_resolved(
    play_gen: u64,
    stream_url_ms: i64,
    cache_hit: bool,
    profile: &str,
    mode: &str,
) {
    update_for_gen(play_gen, |s| {
        s.stream_url_ms = stream_url_ms;
        s.cache_hit = cache_hit;
        s.profile = profile.to_string();
        s.mode = mode.to_string();
    });
}

pub fn record_network(play_gen: u64, dns_tls_ms: i64, ttfb_ms: i64, http_status: i32) {
    update_for_gen(play_gen, |s| {
        if s.dns_tls_ms < 0 && dns_tls_ms >= 0 {
            s.dns_tls_ms = dns_tls_ms;
        }
        if ttfb_ms >= 0 {
            s.ttfb_ms = ttfb_ms;
        }
        if http_status > 0 {
            s.http_status = http_status;
        }
    });
}

pub fn bump_retry(play_gen: u64, reason: &str) {
    update_for_gen(play_gen, |s| {
        s.retry_count = s.retry_count.saturating_add(1);
        if !reason.is_empty() {
            s.error_reason = reason.to_string();
        }
    });
}

pub fn mark_load(play_gen: u64) {
    update_for_gen(play_gen, |s| s.load_ms = s.click_at.elapsed().as_millis() as i64);
}

pub fn finish_audio_started(play_gen: u64) {
    let line = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        let Some(span) = guard.as_mut() else {
            return;
        };
        if span.play_gen != play_gen || span.emitted {
            return;
        }
        span.audio_start_ms = span.click_at.elapsed().as_millis() as i64;
        span.emitted = true;
        span.format_summary()
    };
    eprintln!("{line}");
}

pub fn finish_with_error(play_gen: u64, reason: &str) {
    let line = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        let Some(span) = guard.as_mut() else {
            return;
        };
        if span.play_gen != play_gen || span.emitted {
            return;
        }
        span.audio_start_ms = span.click_at.elapsed().as_millis() as i64;
        if !reason.is_empty() {
            span.error_reason = reason.to_string();
        }
        span.emitted = true;
        span.format_summary()
    };
    eprintln!("{line}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_summary_contains_all_required_fields() {
        let span = YtPerfSpan {
            request_id: "yt-0001".to_string(),
            video_id: "abc123".to_string(),
            play_gen: 7,
            click_at: Instant::now(),
            search_resolve_ms: 120,
            stream_url_ms: 240,
            dns_tls_ms: 35,
            ttfb_ms: 95,
            load_ms: 250,
            audio_start_ms: 380,
            cache_hit: false,
            retry_count: 1,
            http_status: 206,
            mode: "opus".to_string(),
            profile: "IOS".to_string(),
            error_reason: "test \"err\"\nline2".to_string(),
            emitted: true,
        };
        let s = span.format_summary();
        for key in [
            "YT_PERF",
            "search_resolve_ms=120",
            "stream_url_ms=240",
            "player_headers_ms=35",
            "mpv_start_ms=130",
            "probe_ms=95",
            "audio_start_ms=380",
            "cache_hit=false",
            "retry_count=1",
            "http_status=206",
            "error_reason=\"test 'err' line2\"",
        ] {
            assert!(s.contains(key), "missing {key} in {s}");
        }
    }
}
