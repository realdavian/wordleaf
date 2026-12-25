//! The user's own model, at a service that speaks the common chat format of OpenAI, or in a program such as Ollama or
//! LM Studio.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use flows::{StepError, StepFailure, StepFuture, StopCause};
use network_access::{NetworkAccess, NoReply, Reply, ServiceAddress, ServiceKey};
use serde_json::{Value, json};

use crate::known_services::{KnownService, extra_setting, price_of};
use crate::{Answer, Deliver, Ended, ITranslationEngine, listed_models};

/// A model of the user's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub address: ServiceAddress,
    /// Programs on this computer need none.
    pub key: Option<ServiceKey>,
    pub model: String,
}

impl Service {
    /// The model and where it runs, as a report and a saved job name it.
    pub fn name(&self) -> String {
        format!("{} ({})", self.model, self.address.host())
    }

    /// What so many tokens cost at most, in dollars, if the price is known.
    pub fn cost(&self, tokens: Tokens) -> Option<f64> {
        let price = price_of(&self.address, &self.model)?;
        let part = |tokens: u64, price: f64| tokens as f64 * price / 1_000_000.0;
        Some(part(tokens.sent, price.sent) + part(tokens.received, price.received))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tokens {
    pub sent: u64,
    pub received: u64,
}

pub struct ServiceEngine {
    network: NetworkAccess,
    service: Service,
    used: Mutex<Tokens>,
}

impl ServiceEngine {
    pub fn new(network: NetworkAccess, service: Service) -> Self {
        Self {
            network,
            service,
            used: Mutex::default(),
        }
    }

    /// The tokens that the service says it has counted since this engine was made.
    pub fn used(&self) -> Tokens {
        *self.used.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The names of the models that the service has for texts. The service may give them to anybody, so an answer does
    /// not say that the key is right.
    pub async fn listed_models(&self) -> Result<Vec<String>, StepFailure> {
        let service = &self.service;
        let path = KnownService::at(&service.address).map_or("models", |known| known.models_at);
        let reply = self
            .network
            .get(&service.address, path, service.key.as_ref())
            .await
            .map_err(|problem| self.no_reply(problem))?;
        let content: Option<Value> = serde_json::from_slice(&reply.body).ok();
        let error = content.as_ref().and_then(|content| content.get("error"));
        let error = error.filter(|error| !error.is_null());
        if reply.status != 200 || error.is_some() {
            return Err(match self.refused(&reply, error) {
                StepFailure::SkipUnit { .. } => stop(
                    StopCause::NeedsAttention,
                    format!(
                        "{} does not say which models it has.",
                        service.address.host()
                    ),
                ),
                failure => failure,
            });
        }
        let models = content.as_ref().and_then(listed_models::read);
        models.ok_or_else(|| self.is_no_service())
    }

    fn body(&self, prompt: &str) -> Vec<u8> {
        let mut body = json!({
            "model": self.service.model,
            "messages": [{"role": "user", "content": prompt}],
            "stream": false,
        });
        if let Some((name, value)) = extra_setting(&self.service.address) {
            body[name] = value;
        }
        body.to_string().into_bytes()
    }

    async fn ask(&self, prompt: &str) -> Result<Answer, StepFailure> {
        let service = &self.service;
        let reply = self
            .network
            .post(
                &service.address,
                "chat/completions",
                service.key.as_ref(),
                self.body(prompt),
            )
            .await
            .map_err(|problem| self.no_reply(problem))?;
        let content: Option<Value> = serde_json::from_slice(&reply.body).ok();
        // Some services put an error into an answer that says all is well.
        let error = content.as_ref().and_then(|content| content.get("error"));
        let error = error.filter(|error| !error.is_null());
        if reply.status != 200 || error.is_some() {
            return Err(self.refused(&reply, error));
        }
        let choice = content
            .as_ref()
            .and_then(|content| content["choices"].get(0));
        let Some((content, choice)) = content.as_ref().zip(choice) else {
            return Err(self.is_no_service());
        };
        self.count(&content["usage"]);
        let ended = match choice["finish_reason"].as_str() {
            Some("length") => Ended::AtLimit,
            Some("content_filter") => return Err(self.will_not_translate()),
            Some("insufficient_system_resource") => return Err(self.is_busy(None)),
            Some("aborted") => return Err(self.no_clear_answer("broke off its answer")),
            _ => Ended::Finished,
        };
        Ok(Answer {
            text: choice["message"]["content"]
                .as_str()
                .unwrap_or_default()
                .into(),
            ended,
        })
    }

    fn count(&self, usage: &Value) {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        used.sent += usage["prompt_tokens"].as_u64().unwrap_or(0);
        used.received += usage["completion_tokens"].as_u64().unwrap_or(0);
    }

    fn no_reply(&self, problem: NoReply) -> StepFailure {
        let host = self.service.address.host();
        match problem {
            NoReply::NotReached if self.service.address.is_on_this_computer() => stop(
                StopCause::NoConnection,
                format!(
                    "Nothing answers at {}. Is the program with the model running?",
                    self.service.address
                ),
            ),
            NoReply::NotReached => stop(
                StopCause::NoConnection,
                format!("{host} cannot be reached."),
            ),
            NoReply::TooSlow => self.no_clear_answer("did not answer in time"),
            NoReply::BrokenOff => self.no_clear_answer("broke off the connection"),
        }
    }

    /// Sorts what the service said by the table in the engine's README. Its own words are looked at and never passed
    /// on, because they may repeat the text that was sent.
    fn refused(&self, reply: &Reply, error: Option<&Value>) -> StepFailure {
        let host = self.service.address.host();
        let code = error.and_then(|error| error["code"].as_u64());
        let status = match (reply.status, code) {
            (200, Some(code)) => code,
            (200, None) => 500,
            (status, _) => u64::from(status),
        };
        let words = match error {
            Some(error) => error.to_string(),
            None => String::from_utf8_lossy(&reply.body).into_owned(),
        };
        let words = words.to_lowercase();
        let says = |any: &[&str]| any.iter().any(|sign| words.contains(sign));

        let no_credit = || {
            let why =
                format!("The account at {host} has no credit left, or has reached its limit.");
            stop(StopCause::NoCredit, why)
        };
        let key_refused = || {
            let why = match self.service.key {
                Some(_) => format!("{host} refused the key."),
                None => format!("{host} needs a key."),
            };
            stop(StopCause::KeyRejected, why)
        };
        let is_out_of_money = says(&[
            "insufficient_quota",
            "insufficient balance",
            "credit balance",
            "spend_limit",
            "spend limit",
        ]);
        let knows_no_such_model = !self.service.model.is_empty()
            && says(&["model"])
            && says(&[
                "not exist",
                "not found",
                "not a valid",
                "unknown model",
                "invalid model",
            ]);
        match status {
            402 => no_credit(),
            400 | 403 | 429 if is_out_of_money => no_credit(),
            429 | 503 | 529 => self.is_busy(reply.wait),
            403 if says(&["flagged", "moderation"]) => self.will_not_translate(),
            401 | 403 => key_refused(),
            400 if says(&["api key", "api_key", "apikey"]) => key_refused(),
            300..=399 => stop(
                StopCause::NeedsAttention,
                format!("{host} has moved to another address. Look up its address and change it."),
            ),
            400 | 404 | 422 if knows_no_such_model => stop(
                StopCause::NeedsAttention,
                format!("{host} has no model called \"{}\".", self.service.model),
            ),
            400 | 404 if says(&["not a chat model", "chat/completions endpoint"]) => stop(
                StopCause::NeedsAttention,
                format!(
                    "{host} does not offer \"{}\" for translating. Choose another model.",
                    self.service.model
                ),
            ),
            404 | 405 => stop(
                StopCause::NeedsAttention,
                format!(
                    "There is no service for models at {}. Many addresses end with /v1.",
                    self.service.address
                ),
            ),
            408 => self.no_clear_answer("did not answer in time"),
            400..=499 => self.will_not_translate(),
            _ => self.no_clear_answer(&format!("reported a fault of its own (status {status})")),
        }
    }

    fn is_no_service(&self) -> StepFailure {
        let why = format!(
            "What answers at {} is not a service for models. Many addresses end with /v1.",
            self.service.address
        );
        stop(StopCause::NeedsAttention, why)
    }

    fn will_not_translate(&self) -> StepFailure {
        let host = self.service.address.host();
        StepFailure::SkipUnit {
            reason: format!("{host} refuses to translate it, so the original is kept."),
        }
    }

    fn is_busy(&self, wait: Option<Duration>) -> StepFailure {
        StepFailure::WaitAndRetry {
            wait: wait.unwrap_or_default(),
            reason: format!("{} asks to wait.", self.service.address.host()),
        }
    }

    fn no_clear_answer(&self, what: &str) -> StepFailure {
        StepFailure::NoClearAnswer {
            reason: format!("{} {what}.", self.service.address.host()),
        }
    }
}

fn stop(cause: StopCause, why: String) -> StepFailure {
    StepFailure::StopJob { cause, why }
}

impl ITranslationEngine for ServiceEngine {
    fn name(&self) -> String {
        self.service.name()
    }

    fn sends_off_the_computer(&self) -> Option<String> {
        let address = &self.service.address;
        (!address.is_on_this_computer())
            .then(|| format!("the text of the document, to {}", address.host()))
    }

    /// One prompt after the other: a profile for services puts all the texts of a request in one.
    fn answer<'a>(
        &'a self,
        prompts: &'a [String],
        deliver: &'a mut Deliver<'a>,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            for (number, prompt) in prompts.iter().enumerate() {
                let answer = self.ask(prompt).await.map_err(StepError::from)?;
                deliver(number, Ok(answer))?;
            }
            Ok(())
        })
    }
}
