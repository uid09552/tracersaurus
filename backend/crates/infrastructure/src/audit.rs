//! Audit events as structured log lines on the `audit` target, so they can be
//! routed and retained separately from the request log.

use tracersaurus_application::ports::{AuditEvent, AuditLog};

/// Writes audit events with `tracing`, one line each.
#[derive(Debug, Clone, Copy, Default)]
pub struct TracingAuditLog;

impl AuditLog for TracingAuditLog {
    fn record(&self, event: &AuditEvent) {
        let outcome = if event.success { "success" } else { "failure" };
        tracing::info!(
            target: "audit",
            action = event.action.as_str(),
            outcome,
            tenant_id = event.tenant_id.as_deref(),
            user = event.user.as_deref(),
            trace_id = event.trace_id.as_deref(),
            resource = event.resource.as_deref(),
            resource_id = event.resource_id.as_deref(),
            "audit"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::fmt::MakeWriter;

    use super::*;
    use tracersaurus_application::ports::AuditAction;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if let Ok(mut bytes) = self.0.lock() {
                bytes.extend_from_slice(buf);
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Buffer {
        type Writer = Buffer;

        fn make_writer(&'a self) -> Buffer {
            self.clone()
        }
    }

    fn event(action: AuditAction, success: bool) -> AuditEvent {
        AuditEvent {
            action,
            success,
            tenant_id: Some("tenant-a".to_owned()),
            user: Some("alice".to_owned()),
            trace_id: Some("trace-1".to_owned()),
            resource: Some("project".to_owned()),
            resource_id: Some("p-1".to_owned()),
        }
    }

    fn line_for(event: &AuditEvent) -> String {
        let buffer = Buffer::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(buffer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, || TracingAuditLog.record(event));
        let bytes = buffer.0.lock().map(|b| b.clone()).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[test]
    fn a_denial_is_written_with_who_what_and_where() {
        let line = line_for(&event(AuditAction::Denied, false));
        for expected in [
            "\"target\":\"audit\"",
            "\"action\":\"denied\"",
            "\"outcome\":\"failure\"",
            "\"tenant_id\":\"tenant-a\"",
            "\"user\":\"alice\"",
            "\"trace_id\":\"trace-1\"",
            "\"resource\":\"project\"",
            "\"resource_id\":\"p-1\"",
        ] {
            assert!(line.contains(expected), "{expected} missing: {line}");
        }
    }

    #[test]
    fn logins_and_writes_have_their_own_actions() {
        assert!(line_for(&event(AuditAction::Login, true)).contains("\"action\":\"login\""));
        let write = line_for(&event(AuditAction::Write, true));
        assert!(
            write.contains("\"action\":\"write\"") && write.contains("\"outcome\":\"success\"")
        );
    }

    #[test]
    fn unknown_fields_are_left_out_instead_of_printed_as_null() {
        let line = line_for(&AuditEvent {
            tenant_id: None,
            user: None,
            ..event(AuditAction::Denied, false)
        });
        assert!(
            !line.contains("tenant_id") && !line.contains("\"user\""),
            "{line}"
        );
    }
}
