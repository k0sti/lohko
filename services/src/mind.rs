//! Claude, through Anthropic's own library.

use std::time::Duration;

use anthropic::{
    CallError, Client, ClientBuilder,
    types::beta::messages::{
        BetaEffortLevel, BetaFallbacksParam, BetaMessageParam, BetaOutputConfig, BetaStopReason,
        BetaTool, BetaToolInputSchema, MessageCreateParams,
    },
};
use lohko_app::{Answer, Sends, Turn};
use serde::Deserialize;
use serde_json::json;

use crate::settings::Ask;

/// Tokens of an answer. The model thinks with them too.
const MOST: i64 = 8000;
/// Times that it is asked for one answer: it can send something first, and then say it.
const TIMES: usize = 3;
/// Tokens of something that is built.
const MOST_BUILT: i64 = 64_000;

pub fn effort(name: &str) -> Result<BetaEffortLevel, String> {
    Ok(match name {
        "low" => BetaEffortLevel::Low,
        "medium" => BetaEffortLevel::Medium,
        "high" => BetaEffortLevel::High,
        _ => return Err("`effort` is low, medium or high".into()),
    })
}

fn client(ask: &Ask, patience: Duration) -> Result<Client, String> {
    let mut all = ClientBuilder::from_env().timeout(patience).max_retries(1);
    if let Some(key) = &ask.key {
        all = all.api_key(key.get());
    }
    if let Some(address) = &ask.address {
        all = all.base_url(address);
    }
    all.build().map_err(|e| format!("claude: {e}"))
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

fn params(
    ask: &Ask,
    about: &str,
    talk: &[Turn],
    most: i64,
    how: &str,
) -> Result<MessageCreateParams, String> {
    let turns: Vec<BetaMessageParam> = talk
        .iter()
        .map(|turn| match turn.model {
            true => BetaMessageParam::assistant(turn.text.as_str()),
            false => BetaMessageParam::user(turn.text.as_str()),
        })
        .collect();
    let params = MessageCreateParams::new(ask.model.as_str(), turns, most)
        .output_config(BetaOutputConfig::new().effort(effort(how)?))
        // If the model declines, another one may answer. Anthropic chooses which.
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);
    Ok(match about.is_empty() {
        true => params,
        false => params.system(about),
    })
}

/// A long answer, for the person at this machine.
pub async fn build(ask: &Ask, about: &str, talk: &[Turn]) -> Result<String, String> {
    let client = client(ask, Duration::from_secs(600))?;
    // Little thought gives plain boxes.
    let how = if ask.effort == "low" {
        "medium"
    } else {
        &ask.effort
    };
    let params = params(ask, about, talk, MOST_BUILT, how)?;
    let named = |e: &dyn std::fmt::Display| format!("claude: {e}");
    let messages = client.beta().messages();
    let stream = messages.create_stream(params).accumulate().await;
    let reply = stream.map_err(|e| named(&e))?.final_message().await;
    let reply = reply.map_err(|e| named(&e))?;
    match &reply.stop_reason {
        Some(BetaStopReason::EndTurn) => Ok(reply.text()),
        Some(BetaStopReason::MaxTokens) => Err("it became too long. Try something smaller".into()),
        Some(BetaStopReason::Refusal) => Err("claude: it declined".into()),
        other => Err(format!("claude: it stopped with {other:?}")),
    }
}

pub async fn ask(
    ask: &Ask,
    about: &str,
    may: &[(String, String)],
    talk: &[Turn],
) -> Result<Answer, String> {
    let client = client(ask, Duration::from_secs(25))?;
    let mut params = params(ask, about, talk, MOST, &ask.effort)?;
    for (name, what) in may {
        let what = match what.is_empty() {
            true => format!("Sends the message `{name}` to the app"),
            false => what.clone(),
        };
        let schema = BetaToolInputSchema::new()
            .properties(json!({ "name": { "type": "string" } }))
            .required(vec!["name".to_owned()]);
        params = params.add_tool(BetaTool::new(name.as_str(), schema).description(what));
    }

    let (mut sends, mut tokens) = (Sends::new(), 0);
    for time in 1.. {
        let mut reply = match client.beta().messages().create(&params).await {
            Ok(reply) => reply,
            Err(CallError::Timeout(_)) => return Err("claude: it took too long".into()),
            Err(error) => return Err(format!("claude: {error}")),
        };
        let used = &reply.usage;
        tokens += used.input_tokens + used.output_tokens;
        // Another model goes on after what one wrote before it declined. Of the first, only its
        // words are kept.
        if let Some(at) = reply.content.iter().rposition(|b| b.kind() == "fallback") {
            let mut place = 0;
            reply.content.retain(|block| {
                place += 1;
                place > at || matches!(block.kind(), "text" | "fallback")
            });
        }
        let text = reply.text();
        let done = |text: String, sends| {
            Ok(Answer::Answered {
                text: text.trim().to_owned(),
                tokens: u32::try_from(tokens).unwrap_or(u32::MAX),
                sends,
            })
        };
        match &reply.stop_reason {
            Some(BetaStopReason::EndTurn) => return done(text, sends),
            Some(BetaStopReason::ToolUse) => {
                let mut results = Vec::new();
                for call in reply.tool_uses() {
                    results.push(match call.parse_input::<Named>() {
                        Ok(input) => {
                            sends.push((call.name.clone(), input.name));
                            call.result("Sent.")
                        }
                        Err(error) => call.error_result(error.to_string()),
                    });
                }
                if !text.trim().is_empty() || time == TIMES {
                    return done(text, sends);
                }
                let results = BetaMessageParam::user(results);
                params = params.add_message(reply).add_message(results);
            }
            Some(BetaStopReason::Refusal) => return Err("claude: it declined".into()),
            other => return Err(format!("claude: it stopped with {other:?}")),
        }
    }
    unreachable!()
}
