//! Sending the stored deliveries (docs/designs/webhooks.md, REQ-WHK-005 to
//! 007): what a request says, when an attempt is repeated and when a delivery
//! is given up. Claiming the jobs, reading and writing the rows and the HTTPS
//! request itself are ports.
//!
//! Delivery is at least once: a send whose result could not be stored is sent
//! again, under the same `webhook-id`.

use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use serde_json::{Map, Value, json};
use tracersaurus_domain::{DeliveryFailure, EventKind, TenantId, WebhookEventType, rfc3339};

use crate::webhooks::DELIVERY_ATTEMPTS_MAX;

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The pause after the first failed attempt; it doubles with each one.
pub const RETRY_PAUSE_FIRST: Duration = Duration::from_secs(30);
/// The longest pause between two attempts.
pub const RETRY_PAUSE_MAX: Duration = Duration::from_secs(60 * 60);
/// A webhook switches itself off after this many deliveries in a row that used
/// up their attempts.
pub const FAILURES_BEFORE_PAUSE: i32 = 3;

/// A job a worker holds the lease of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryJob {
    pub id: String,
    pub tenant: TenantId,
    pub delivery_id: String,
    /// How often the job was claimed, this time included.
    pub claims: i32,
    pub max_claims: i32,
}

/// An ID and the name it has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub id: String,
    pub name: String,
}

/// What a delivery tells. It never names who recorded the event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNotice {
    pub event_type: WebhookEventType,
    pub project: Named,
    pub service: Named,
    /// The name is the version.
    pub service_version: Named,
    pub stage: Named,
    pub event_id: String,
    pub kind: EventKind,
    pub actual_at: Option<SystemTime>,
    pub planned_date: Option<String>,
    pub reason: Option<String>,
    pub supersedes: Option<String>,
    pub source: String,
    pub recorded_at: SystemTime,
}

impl ReleaseNotice {
    /// The body of the request.
    pub fn body(&self) -> Vec<u8> {
        let named = |named: &Named| json!({ "id": named.id, "name": named.name });
        let mut event = Map::new();
        for (field, value) in [
            ("id", Some(self.event_id.clone())),
            ("kind", Some(self.kind.as_str().to_owned())),
            ("plannedDate", self.planned_date.clone()),
            ("actualAt", self.actual_at.map(rfc3339)),
            ("reason", self.reason.clone()),
            ("supersedes", self.supersedes.clone()),
            ("recordedAt", Some(rfc3339(self.recorded_at))),
            ("source", Some(self.source.clone())),
        ] {
            if let Some(value) = value {
                event.insert(field.to_owned(), Value::String(value));
            }
        }
        json!({
            "type": self.event_type.as_str(),
            "timestamp": rfc3339(self.recorded_at),
            "data": {
                "project": named(&self.project),
                "service": named(&self.service),
                "serviceVersion": {
                    "id": self.service_version.id,
                    "version": self.service_version.name,
                },
                "stage": named(&self.stage),
                "event": event,
            }
        })
        .to_string()
        .into_bytes()
    }
}

/// A delivery that is to be sent now. Not `Debug`: the address is a secret.
#[derive(Clone)]
pub struct PendingDelivery {
    pub webhook_id: String,
    /// Attempts made before this one.
    pub attempts: u32,
    pub url: String,
    pub notice: ReleaseNotice,
}

/// What the queue found for a job.
pub enum Loaded {
    /// The delivery is deleted or finished: nothing is left to do.
    Gone,
    /// The webhook is not active.
    SwitchedOff,
    /// Another delivery of the webhook is on its way; the queue has put this
    /// job back.
    Busy,
    Send(Box<PendingDelivery>),
}

/// How a claimed job ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    /// There was no delivery.
    Done,
    SwitchedOff,
    Succeeded {
        status: u16,
    },
    Retry {
        status: Option<u16>,
        failure: DeliveryFailure,
        after: Duration,
    },
    /// The last attempt failed.
    Failed {
        status: Option<u16>,
        failure: DeliveryFailure,
    },
}

/// The store cannot answer; the cause is in the log. The job stays leased and
/// is claimed again later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueUnavailable;

/// The delivery jobs and their deliveries.
pub trait DeliveryQueue: Send + Sync {
    /// Leases the next due job of any tenant, leaving out tenants that have as
    /// many on their way as they may.
    fn claim(&self) -> Fut<'_, Result<Option<DeliveryJob>, QueueUnavailable>>;

    fn load<'a>(&'a self, job: &'a DeliveryJob) -> Fut<'a, Result<Loaded, QueueUnavailable>>;

    /// Stores the result on the delivery, the webhook and the job in one step.
    /// A webhook at [`FAILURES_BEFORE_PAUSE`] switches itself off.
    fn finish<'a>(
        &'a self,
        job: &'a DeliveryJob,
        finish: Finish,
    ) -> Fut<'a, Result<(), QueueUnavailable>>;
}

/// One request to make. Not `Debug`: the address is a secret.
pub struct OutgoingWebhook<'a> {
    pub tenant: &'a TenantId,
    pub webhook_id: &'a str,
    /// The `webhook-id` header: the same on every attempt.
    pub delivery_id: &'a str,
    pub url: &'a str,
    pub body: &'a [u8],
}

/// What became of one attempt. Of the answer only the status is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendResult {
    Delivered {
        status: u16,
    },
    Failed {
        status: Option<u16>,
        failure: DeliveryFailure,
    },
}

/// Signs and posts a request to an address the operator allows.
pub trait WebhookSender: Send + Sync {
    fn send<'a>(&'a self, request: OutgoingWebhook<'a>) -> Fut<'a, SendResult>;
}

/// What one job led to, for logs and metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handled {
    Succeeded,
    Retried(DeliveryFailure),
    Failed(DeliveryFailure),
    /// Nothing to send.
    Dropped,
    Deferred,
}

/// The pause before the next attempt after `attempts` failed ones.
pub fn retry_pause(attempts: u32) -> Duration {
    // Beyond 8 doublings the pause is past the cap anyway.
    let doublings = attempts.saturating_sub(1).min(8);
    (RETRY_PAUSE_FIRST * (1 << doublings)).min(RETRY_PAUSE_MAX)
}

/// The delivery use case.
pub struct Deliveries {
    queue: Arc<dyn DeliveryQueue>,
    sender: Arc<dyn WebhookSender>,
}

impl Deliveries {
    pub fn new(queue: Arc<dyn DeliveryQueue>, sender: Arc<dyn WebhookSender>) -> Self {
        Self { queue, sender }
    }

    pub async fn claim(&self) -> Result<Option<DeliveryJob>, QueueUnavailable> {
        self.queue.claim().await
    }

    /// Sends what `job` stands for and stores the result.
    pub async fn deliver(&self, job: &DeliveryJob) -> Result<Handled, QueueUnavailable> {
        let (finish, handled) = match self.queue.load(job).await? {
            Loaded::Busy => return Ok(Handled::Deferred),
            Loaded::Gone => (Finish::Done, Handled::Dropped),
            Loaded::SwitchedOff => (
                Finish::SwitchedOff,
                Handled::Failed(DeliveryFailure::SwitchedOff),
            ),
            // Its worker stopped without a result more often than there are
            // attempts. Claims that led to an attempt do not count.
            Loaded::Send(delivery) if lost_claims(job, &delivery) > job.max_claims => {
                given_up(None, DeliveryFailure::ConnectionFailed)
            }
            Loaded::Send(delivery) => self.attempt(job, &delivery).await,
        };
        self.queue.finish(job, finish).await?;
        Ok(handled)
    }

    async fn attempt(&self, job: &DeliveryJob, delivery: &PendingDelivery) -> (Finish, Handled) {
        let body = delivery.notice.body();
        let result = self
            .sender
            .send(OutgoingWebhook {
                tenant: &job.tenant,
                webhook_id: &delivery.webhook_id,
                delivery_id: &job.delivery_id,
                url: &delivery.url,
                body: &body,
            })
            .await;
        match result {
            SendResult::Delivered { status } => (Finish::Succeeded { status }, Handled::Succeeded),
            SendResult::Failed { status, failure } => {
                let attempts = delivery.attempts.saturating_add(1);
                if attempts >= u32::try_from(DELIVERY_ATTEMPTS_MAX).unwrap_or(u32::MAX) {
                    given_up(status, failure)
                } else {
                    let after = retry_pause(attempts);
                    (
                        Finish::Retry {
                            status,
                            failure,
                            after,
                        },
                        Handled::Retried(failure),
                    )
                }
            }
        }
    }
}

/// The claims of `job` that no attempt came of, this one included.
fn lost_claims(job: &DeliveryJob, delivery: &PendingDelivery) -> i32 {
    job.claims
        .saturating_sub(i32::try_from(delivery.attempts).unwrap_or(i32::MAX))
}

fn given_up(status: Option<u16>, failure: DeliveryFailure) -> (Finish, Handled) {
    (Finish::Failed { status, failure }, Handled::Failed(failure))
}
