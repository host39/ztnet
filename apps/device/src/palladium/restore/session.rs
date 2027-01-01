//! Only a pending revision returned by this invocation can be confirmed or rolled back.
use std::fs::File;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::palladium::read_export;
use crate::palladium::restore::{BackupCapabilities, CHANGED, Review, read};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Session {
    session: String,
}

#[derive(Deserialize)]
struct Change {
    rules_revision: String,
    status_revision: String,
    pending: Option<Trial>,
}

#[derive(Deserialize)]
struct Trial {
    revision: String,
    deadline: String,
    effective: bool,
}

enum Outcome {
    Immediate(Change),
    Saved(Change),
    RolledBack(Change),
}

fn status() -> Result<Value, String> {
    read(&json!({"version":2,"op":"status"}), "firewall status")
}

fn matches_status(change: &Change, state: &Value) -> bool {
    !change.rules_revision.is_empty()
        && !change.status_revision.is_empty()
        && state["rules_revision"] == change.rules_revision
        && state["status_revision"] == change.status_revision
}

fn idle(state: &Value) -> bool {
    state.get("pending").is_none() && state.get("reason").is_none()
}

impl Review {
    pub fn apply(
        mut self,
        guard: File,
        keep: impl FnOnce(&str, bool) -> Result<bool, String>,
    ) -> Result<(), String> {
        let scope = &self.current.capabilities;
        scope.require_session()?;
        let before = status()?;
        if !idle(&before)
            || before["rules_revision"] != scope.revision("rules_revision")?
            || before["status_revision"] != scope.revision("status_revision")?
        {
            return Err(
                "A firewall change is pending or the status changed. Review the backup again."
                    .into(),
            );
        }
        scope.unchanged()?;
        let token: Session = read(&json!({"version":2,"op":"open_session"}), "session")?;
        if token.session.is_empty() {
            return Err("Invalid Palladium session.".into());
        }

        let result = token.replace(&mut self, guard, |deadline, effective| {
            keep(deadline, effective && before["on"] == true)
        });
        let immediate = matches!(result, Ok(Outcome::Immediate(_)));
        let scope = &self.current.capabilities;
        let closed = token.close(scope);
        let verified = self.verify(result);
        let outcome = if closed {
            verified
        } else {
            Err("Could not verify session closure. Check the saved rules and any pending change in Palladium.".into())
        };
        outcome.map_err(|error| {
            if immediate {
                format!("Palladium reported an immediate save. {error}")
            } else {
                error
            }
        })
    }

    fn verify(&self, result: Result<Outcome, String>) -> Result<(), String> {
        let scope = &self.current.capabilities;
        let verified = (|| {
            let latest = scope.fresh()?;
            let state = status()?;
            let (mut saved, _) = read_export()?;
            latest.unchanged()?;
            if !idle(&state)
                || state["rules_revision"] != latest.revision("rules_revision")?
                || state["status_revision"] != latest.revision("status_revision")?
            {
                return Err(CHANGED.to_string());
            }
            saved
                .containers
                .sort_by(|left, right| left.id.cmp(&right.id));
            Ok((state, saved))
        })()
        .map_err(
            |_| "Could not verify the restore outcome. Inspect Palladium before trying again.",
        )?;
        let (state, saved) = verified;
        let prior = saved == self.current.export;
        let desired = saved == self.wanted;
        let (change, kept) = match result {
            Ok(Outcome::Immediate(change) | Outcome::Saved(change)) => (change, true),
            Ok(Outcome::RolledBack(change)) => (change, false),
            Err(error) => {
                let observed = if prior {
                    "The previous policy is currently saved."
                } else if desired {
                    "The proposed policy is currently saved."
                } else {
                    "Another policy is currently saved."
                };
                return Err(format!("{error} {observed}"));
            }
        };
        if !matches_status(&change, &state)
            || change.pending.is_some()
            || change.rules_revision == scope.revision("rules_revision")?
            || (kept && !desired)
            || (!kept && !prior)
        {
            return Err(
                "Could not verify the restore outcome. Review the current policy in Palladium."
                    .into(),
            );
        }
        if kept {
            Ok(())
        } else {
            Err("The firewall trial was rolled back.".into())
        }
    }
}

impl Session {
    fn replace(
        &self,
        review: &mut Review,
        guard: File,
        keep: impl FnOnce(&str, bool) -> Result<bool, String>,
    ) -> Result<Outcome, String> {
        let scope = &review.current.capabilities;
        scope.unchanged()?;
        review.proposal["op"] = json!("replace");
        review.proposal["session"] = json!(self.session);
        let change: Change = read(&review.proposal, "replacement")
            .map_err(|_| "Palladium did not acknowledge the replacement.")?;
        drop(guard);
        let Some(trial) = &change.pending else {
            // Console membership is decided at replace time by Palladium.
            if change.rules_revision.is_empty()
                || change.status_revision.is_empty()
                || change.rules_revision == scope.revision("rules_revision")?
            {
                return Err("Invalid replacement acknowledgement.".into());
            }
            return Ok(Outcome::Immediate(change));
        };
        if trial.revision.is_empty() || change.rules_revision != scope.revision("rules_revision")? {
            return Err("Invalid pending change.".into());
        }
        let accept = self.confirmable(scope, &change, trial)?
            && keep(&trial.deadline, trial.effective).unwrap_or(false)
            && self.confirmable(scope, &change, trial)?;
        scope.fresh()?;
        let operation = if accept { "confirm" } else { "rollback" };
        let request = json!({
            "version":2, "op":operation, "session":self.session,
            "pending_revision":trial.revision
        });
        let resolved = read(&request, operation)
            .map_err(|_| format!("Palladium did not acknowledge {operation}."))?;
        Ok(if accept {
            Outcome::Saved(resolved)
        } else {
            Outcome::RolledBack(resolved)
        })
    }

    fn confirmable(
        &self,
        scope: &BackupCapabilities,
        change: &Change,
        trial: &Trial,
    ) -> Result<bool, String> {
        let state = status()?;
        let pending = &state["pending"];
        let latest = scope.fresh()?;
        Ok(matches_status(change, &state)
            && latest.revision("rules_revision")? == change.rules_revision
            && latest.revision("status_revision")? == change.status_revision
            && scope.revisions["inventory_revision"] == latest.revisions["inventory_revision"]
            && state["reason"] == "confirmation_pending"
            && pending["confirmable"] == true
            && pending["revision"] == trial.revision
            && pending["effective"] == trial.effective
            && pending["deadline"] == trial.deadline)
    }

    fn close(&self, scope: &BackupCapabilities) -> bool {
        scope.fresh().is_ok()
            && read::<Value>(
                &json!({"version":2,"op":"close_session","session":self.session}),
                "session closure",
            )
            .is_ok_and(|reply| reply["closed"] == true)
    }
}
