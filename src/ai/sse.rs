//! Zero-dependency, UTF-8-safe Server-Sent Events (SSE) line reader with
//! cooperative cancellation via [`AbortHandle`].

use super::{AbortHandle, AiError};
use std::io::{BufRead, Read};

/// Maximum bytes allowed for a single SSE line (256 KiB).
const MAX_SSE_LINE_BYTES: usize = 256 * 1024;
/// Maximum cumulative bytes allowed for a single SSE event frame (2 MiB).
const MAX_SSE_EVENT_BYTES: usize = 2 * 1024 * 1024;

/// One decoded SSE event frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseFrame {
    pub event: Option<String>,
    pub data: String,
}

/// Read SSE frames sequentially from any [`BufRead`] stream (HTTP body or in-memory cursor).
///
/// Calls `on_frame` for every complete event block (terminated by a blank line or EOF).
/// Checks `abort` before every read so cancellation interrupts promptly between tokens.
pub fn read_sse_stream<R, F>(
    reader: &mut R,
    abort: &AbortHandle,
    mut on_frame: F,
) -> Result<(), AiError>
where
    R: BufRead,
    F: FnMut(SseFrame) -> Result<bool, AiError>,
{
    let mut line = String::new();
    let mut event_name: Option<String> = None;
    let mut data_lines: Vec<String> = Vec::new();
    let mut event_bytes: usize = 0;

    loop {
        if abort.is_aborted() {
            return Err(AiError::Cancelled);
        }
        line.clear();
        let read = reader
            .take((MAX_SSE_LINE_BYTES + 1) as u64)
            .read_line(&mut line)
            .map_err(|e| AiError::Network(format!("读取流式响应失败：{e}")))?;

        if line.len() > MAX_SSE_LINE_BYTES {
            return Err(AiError::Network("流式响应单行超过大小上限，已中止".into()));
        }

        if abort.is_aborted() {
            return Err(AiError::Cancelled);
        }

        if read == 0 {
            // Flush any trailing unterminated frame at EOF.
            if !data_lines.is_empty() {
                let frame = SseFrame {
                    event: event_name.take(),
                    data: data_lines.join("\n"),
                };
                data_lines.clear();
                let _ = on_frame(frame)?;
            }
            return Ok(());
        }

        let trimmed = line.trim_end_matches(['\r', '\n']);

        if trimmed.is_empty() {
            if !data_lines.is_empty() {
                let frame = SseFrame {
                    event: event_name.take(),
                    data: data_lines.join("\n"),
                };
                data_lines.clear();
                event_bytes = 0;
                let keep_going = on_frame(frame)?;
                if !keep_going {
                    return Ok(());
                }
            } else {
                event_name = None;
                event_bytes = 0;
            }
            continue;
        }

        // SSE comment / heartbeat line (e.g. `: OPENROUTER PROCESSING` or `: keep-alive`)
        if trimmed.starts_with(':') {
            continue;
        }

        let (field, raw_value) = match trimmed.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (trimmed, ""),
        };

        match field {
            "event" => {
                if !raw_value.is_empty() {
                    event_name = Some(raw_value.to_owned());
                }
            }
            "data" => {
                event_bytes = event_bytes.saturating_add(raw_value.len() + 1);
                if event_bytes > MAX_SSE_EVENT_BYTES {
                    return Err(AiError::Network("流式响应单帧超过大小上限，已中止".into()));
                }
                data_lines.push(raw_value.to_owned());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn parses_crlf_comments_multiline_data_and_done() {
        let payload = concat!(
            ": keep-alive\r\n",
            "event: message\r\n",
            "data: {\"a\": 1}\r\n",
            "\r\n",
            "data: line1\n",
            "data: line2\n",
            "\n",
            "data: [DONE]\n\n"
        );
        let mut cursor = Cursor::new(payload.as_bytes());
        let abort = AbortHandle::new();
        let mut frames = Vec::new();
        read_sse_stream(&mut cursor, &abort, |frame| {
            let stop = frame.data == "[DONE]";
            frames.push(frame);
            Ok(!stop)
        })
        .unwrap();

        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].event.as_deref(), Some("message"));
        assert_eq!(frames[0].data, "{\"a\": 1}");
        assert_eq!(frames[1].event, None);
        assert_eq!(frames[1].data, "line1\nline2");
        assert_eq!(frames[2].data, "[DONE]");
    }

    #[test]
    fn rejects_oversized_sse_line() {
        let huge = format!("data: {}\n\n", "a".repeat(MAX_SSE_LINE_BYTES + 16));
        let mut cursor = Cursor::new(huge.as_bytes());
        let abort = AbortHandle::new();
        let err = read_sse_stream(&mut cursor, &abort, |_| Ok(true)).unwrap_err();
        assert!(matches!(err, AiError::Network(_)));
    }

    #[test]
    fn respects_cooperative_abort() {
        let payload = "data: one\n\ndata: two\n\ndata: three\n\n";
        let mut cursor = Cursor::new(payload.as_bytes());
        let abort = AbortHandle::new();
        let mut seen = Vec::new();
        let err = read_sse_stream(&mut cursor, &abort, |frame| {
            seen.push(frame.data);
            abort.abort();
            Ok(true)
        })
        .unwrap_err();
        assert!(matches!(err, AiError::Cancelled));
        assert_eq!(seen, vec!["one"]);
    }
}
