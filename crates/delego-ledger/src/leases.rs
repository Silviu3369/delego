//! Leases and fencing (architecture.md §8.6).
//!
//! A worker owns a run only while it holds the run's lease. Every claim increases the run's
//! fence, and every ledger write presents the fence of the lease it was made under
//! ([`crate::operations::check_fence`]), so a worker whose lease expired and was taken over can no
//! longer change anything. Fencing cannot undo a request an external system already accepted;
//! that is what reconciliation is for.
//!
//! A lease is valid while `now <= expires_at`. Claims and releases are recorded as events.
//! Renewals are not: they only move the expiry forward, every few seconds, and would flood the
//! log without telling anything new.

use crate::events::{self, LedgerError, NewEvent, StreamId};
use crate::operations::Fence;
use delego_domain::{EventId, RunId, Timestamp};
use delego_storage::Database;
use delego_storage::rusqlite::{OptionalExtension, params};

/// A held lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub run: RunId,
    pub owner: String,
    pub fence: i64,
    pub expires_at: Timestamp,
}

impl Lease {
    /// The fence to present with every ledger write made under this lease.
    pub fn fence(&self) -> Fence {
        Fence {
            run: self.run,
            value: self.fence,
        }
    }
}

fn validate(owner: &str, duration_ms: i64) -> Result<(), LedgerError> {
    if owner.is_empty() {
        return Err(LedgerError::InvalidLease("empty owner".to_string()));
    }
    if duration_ms <= 0 {
        return Err(LedgerError::InvalidLease(
            "duration must be positive".to_string(),
        ));
    }
    Ok(())
}

fn lease_event(id: EventId, run: RunId, kind: &str, now: Timestamp) -> NewEvent {
    NewEvent {
        id,
        stream: StreamId::Run(run),
        kind: kind.to_string(),
        schema_version: 1,
        causation_id: None,
        correlation_id: None,
        payload_ref: None,
        payload_hash: None,
        created_at: now,
    }
}

/// Claims `run` for `owner` if it has no lease or its lease expired before `now`. Returns
/// `None` when someone else holds a valid lease.
///
/// Invariant: the update and the fence increase happen in one statement, inside a `BEGIN
/// IMMEDIATE` transaction, so of two workers racing for the same run exactly one wins.
pub fn claim(
    database: &Database,
    run: RunId,
    owner: &str,
    now: Timestamp,
    duration_ms: i64,
    event_id: EventId,
) -> Result<Option<Lease>, LedgerError> {
    validate(owner, duration_ms)?;
    let expires_at = now
        .checked_add_millis(duration_ms)
        .ok_or_else(|| LedgerError::InvalidLease("expiry overflows".to_string()))?;
    let owner = owner.to_string();
    database.writer().transact(move |tx| {
        let changed = tx.execute(
            "UPDATE runs SET lease_owner = ?1, lease_expires_at = ?2, fence = fence + 1
             WHERE id = ?3 AND (lease_owner IS NULL OR lease_expires_at < ?4)",
            params![
                owner,
                expires_at.unix_millis(),
                run.to_string(),
                now.unix_millis()
            ],
        )?;
        if changed == 0 {
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM runs WHERE id = ?1",
                    params![run.to_string()],
                    |r| r.get(0),
                )
                .optional()?;
            return match exists {
                None => Err(LedgerError::UnknownRun),
                Some(_) => Ok(None),
            };
        }
        let fence: i64 = tx.query_row(
            "SELECT fence FROM runs WHERE id = ?1",
            params![run.to_string()],
            |r| r.get(0),
        )?;
        events::append(tx, &lease_event(event_id, run, "run.lease_claimed", now))?;
        Ok(Some(Lease {
            run,
            owner,
            fence,
            expires_at,
        }))
    })
}

/// Moves the expiry of a lease the worker still holds. Fails with [`LedgerError::LeaseLost`]
/// when the lease expired or was taken over; the worker must then stop dispatching new
/// operations (architecture.md §8.6).
pub fn renew(
    database: &Database,
    lease: &Lease,
    now: Timestamp,
    duration_ms: i64,
) -> Result<Lease, LedgerError> {
    validate(&lease.owner, duration_ms)?;
    let expires_at = now
        .checked_add_millis(duration_ms)
        .ok_or_else(|| LedgerError::InvalidLease("expiry overflows".to_string()))?;
    let held = lease.clone();
    database.writer().transact(move |tx| {
        let changed = tx.execute(
            "UPDATE runs SET lease_expires_at = ?1
             WHERE id = ?2 AND lease_owner = ?3 AND fence = ?4 AND lease_expires_at >= ?5",
            params![
                expires_at.unix_millis(),
                held.run.to_string(),
                held.owner,
                held.fence,
                now.unix_millis()
            ],
        )?;
        if changed == 0 {
            return Err(LedgerError::LeaseLost);
        }
        Ok(Lease { expires_at, ..held })
    })
}

/// Gives a held lease back, so another worker can claim the run at once.
/// Who holds the run's lease now, and until when; `None` when no worker holds it. A lease past
/// its expiry is still returned: the caller decides with its own clock.
pub fn lease_holder(
    connection: &delego_storage::rusqlite::Connection,
    run: RunId,
) -> Result<Option<(String, Timestamp)>, LedgerError> {
    let row: Option<(Option<String>, Option<i64>)> = connection
        .query_row(
            "SELECT lease_owner, lease_expires_at FROM runs WHERE id = ?1",
            params![run.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match row {
        Some((Some(owner), Some(expires_at))) => {
            Some((owner, Timestamp::from_unix_millis(expires_at)))
        }
        _ => None,
    })
}

pub fn release(
    database: &Database,
    lease: &Lease,
    now: Timestamp,
    event_id: EventId,
) -> Result<(), LedgerError> {
    let held = lease.clone();
    database.writer().transact(move |tx| {
        let changed = tx.execute(
            "UPDATE runs SET lease_owner = NULL, lease_expires_at = NULL
             WHERE id = ?1 AND lease_owner = ?2 AND fence = ?3",
            params![held.run.to_string(), held.owner, held.fence],
        )?;
        if changed == 0 {
            return Err(LedgerError::LeaseLost);
        }
        events::append(
            tx,
            &lease_event(event_id, held.run, "run.lease_released", now),
        )?;
        Ok(())
    })
}
