use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, UNIX_EPOCH},
};

use serde_json::{Value, json};
use tracersaurus_domain::{DeliveryFailure, EventKind, TenantId, WebhookEventType};

use crate::webhook_delivery::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn notice() -> ReleaseNotice {
    let named = |id: &str, name: &str| Named {
        id: id.to_owned(),
        name: name.to_owned(),
    };
    ReleaseNotice {
        event_type: WebhookEventType::Recorded,
        project: named("p", "shop"),
        service: named("s", "orders"),
        service_version: named("v", "2.5.0"),
        stage: named("g", "prod"),
        event_id: "e".to_owned(),
        kind: EventKind::Released,
        actual_at: Some(UNIX_EPOCH + Duration::from_secs(1_800_091_800)),
        planned_date: None,
        reason: None,
        supersedes: None,
        source: "ci".to_owned(),
        recorded_at: UNIX_EPOCH + Duration::from_micros(1_800_091_802_114_000),
    }
}

/// REQ-WHK-005: the body of the design.
#[test]
fn req_whk_005_the_body_names_the_release_and_leaves_out_what_is_not_set() -> TestResult {
    let body: Value = serde_json::from_slice(&notice().body())?;
    assert_eq!(
        body,
        json!({
            "type": "release.recorded",
            "timestamp": "2027-01-16T09:30:02.114Z",
            "data": {
                "project": { "id": "p", "name": "shop" },
                "service": { "id": "s", "name": "orders" },
                "serviceVersion": { "id": "v", "version": "2.5.0" },
                "stage": { "id": "g", "name": "prod" },
                "event": { "id": "e", "kind": "released", "actualAt": "2027-01-16T09:30:00Z",
                    "recordedAt": "2027-01-16T09:30:02.114Z", "source": "ci" }
            }
        })
    );
    let mut corrected = notice();
    corrected.kind = EventKind::Planned;
    corrected.actual_at = None;
    corrected.planned_date = Some("2027-04-01".to_owned());
    corrected.reason = Some("too early".to_owned());
    corrected.supersedes = Some("d".to_owned());
    let body: Value = serde_json::from_slice(&corrected.body())?;
    assert_eq!(
        body["data"]["event"],
        json!({ "id": "e", "kind": "planned", "plannedDate": "2027-04-01", "reason": "too early",
            "supersedes": "d", "recordedAt": "2027-01-16T09:30:02.114Z", "source": "ci" })
    );
    Ok(())
}

/// REQ-WHK-006: 30 s, doubling, at most an hour; ten attempts take about three.
#[test]
fn req_whk_006_the_pauses_double_up_to_an_hour() {
    let pauses: Vec<u64> = (1..=9).map(|n| retry_pause(n).as_secs()).collect();
    assert_eq!(pauses, [30, 60, 120, 240, 480, 960, 1920, 3600, 3600]);
    assert_eq!(retry_pause(u32::MAX), RETRY_PAUSE_MAX);
}

#[derive(Default)]
struct Fake {
    loaded: Mutex<Option<Loaded>>,
    finished: Mutex<Vec<Finish>>,
    sent: Mutex<Vec<String>>,
    answer: Mutex<Option<SendResult>>,
}

type Fut<'a, T> = std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>>;

impl DeliveryQueue for Fake {
    fn claim(&self) -> Fut<'_, Result<Option<DeliveryJob>, QueueUnavailable>> {
        Box::pin(async { Ok(None) })
    }

    fn load<'a>(&'a self, _: &'a DeliveryJob) -> Fut<'a, Result<Loaded, QueueUnavailable>> {
        Box::pin(async {
            let loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
            let mut loaded = loaded;
            loaded.take().ok_or(QueueUnavailable)
        })
    }

    fn finish<'a>(
        &'a self,
        _: &'a DeliveryJob,
        finish: Finish,
    ) -> Fut<'a, Result<(), QueueUnavailable>> {
        Box::pin(async move {
            self.finished
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(finish);
            Ok(())
        })
    }
}

impl WebhookSender for Fake {
    fn send<'a>(&'a self, request: OutgoingWebhook<'a>) -> Fut<'a, SendResult> {
        Box::pin(async move {
            self.sent
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(request.delivery_id.to_owned());
            self.answer
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .unwrap_or(SendResult::Delivered { status: 200 })
        })
    }
}

fn pending(attempts: u32) -> Loaded {
    Loaded::Send(Box::new(PendingDelivery {
        webhook_id: "w".to_owned(),
        attempts,
        url: "https://hooks.example.com/x".to_owned(),
        notice: notice(),
    }))
}

async fn run(
    loaded: Loaded,
    answer: SendResult,
    claims: i32,
) -> Result<(Handled, Vec<Finish>, usize), Box<dyn std::error::Error>> {
    let fake = Arc::new(Fake::default());
    *fake.loaded.lock().unwrap_or_else(PoisonError::into_inner) = Some(loaded);
    *fake.answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
    let job = DeliveryJob {
        id: "j".to_owned(),
        tenant: TenantId::new("0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f")?,
        delivery_id: "d".to_owned(),
        claims,
        max_claims: 10,
    };
    let handled = Deliveries::new(fake.clone(), fake.clone())
        .deliver(&job)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let finished = fake.finished.lock().unwrap_or_else(PoisonError::into_inner);
    let sent = fake.sent.lock().unwrap_or_else(PoisonError::into_inner);
    Ok((handled, finished.clone(), sent.len()))
}

const OK: SendResult = SendResult::Delivered { status: 204 };
const DOWN: SendResult = SendResult::Failed {
    status: Some(503),
    failure: DeliveryFailure::Status,
};

#[tokio::test]
async fn req_whk_005_an_answer_of_success_finishes_the_delivery() -> TestResult {
    let (handled, finished, sent) = run(pending(0), OK, 1).await?;
    assert_eq!((handled, sent), (Handled::Succeeded, 1));
    assert_eq!(finished, [Finish::Succeeded { status: 204 }]);
    Ok(())
}

#[tokio::test]
async fn req_whk_006_a_failure_is_repeated_until_the_tenth_attempt() -> TestResult {
    let (handled, finished, _) = run(pending(1), DOWN, 2).await?;
    assert_eq!(handled, Handled::Retried(DeliveryFailure::Status));
    assert_eq!(
        finished,
        [Finish::Retry {
            status: Some(503),
            failure: DeliveryFailure::Status,
            after: Duration::from_secs(60)
        }]
    );
    let (handled, finished, _) = run(pending(9), DOWN, 10).await?;
    assert_eq!(handled, Handled::Failed(DeliveryFailure::Status));
    assert_eq!(
        finished,
        [Finish::Failed {
            status: Some(503),
            failure: DeliveryFailure::Status
        }]
    );
    Ok(())
}

#[tokio::test]
async fn req_whk_006_nothing_is_sent_when_there_is_nothing_to_send() -> TestResult {
    for (loaded, handled, finish) in [
        (Loaded::Gone, Handled::Dropped, Some(Finish::Done)),
        (
            Loaded::SwitchedOff,
            Handled::Failed(DeliveryFailure::SwitchedOff),
            Some(Finish::SwitchedOff),
        ),
        (Loaded::Busy, Handled::Deferred, None),
    ] {
        let (got, finished, sent) = run(loaded, OK, 1).await?;
        assert_eq!((got, sent), (handled, 0));
        assert_eq!(finished, Vec::from_iter(finish));
    }
    Ok(())
}

/// A job whose worker died again and again is given up, not sent for ever.
#[tokio::test]
async fn req_whk_006_a_job_claimed_too_often_is_given_up() -> TestResult {
    let (handled, finished, sent) = run(pending(0), OK, 11).await?;
    assert_eq!(
        (handled, sent),
        (Handled::Failed(DeliveryFailure::ConnectionFailed), 0)
    );
    assert_eq!(
        finished,
        [Finish::Failed {
            status: None,
            failure: DeliveryFailure::ConnectionFailed
        }]
    );
    Ok(())
}

/// Claims that ended without a result (the worker died) use none of the ten
/// attempts (#262).
#[tokio::test]
async fn req_whk_006_a_crashed_worker_uses_up_no_attempt() -> TestResult {
    let (handled, _, sent) = run(pending(8), OK, 12).await?;
    assert_eq!((handled, sent), (Handled::Succeeded, 1));
    // More claims without a result than there are attempts: give up.
    let (handled, _, sent) = run(pending(8), OK, 19).await?;
    assert_eq!(
        (handled, sent),
        (Handled::Failed(DeliveryFailure::ConnectionFailed), 0)
    );
    Ok(())
}
