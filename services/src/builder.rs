//! A model for the person at this machine themselves, as they build. It may think for longer than
//! one that an app asks, and it tells them what went wrong.

use std::time::Duration;

use lohko_app::Turn;
use tokio::sync::oneshot::{Receiver, Sender, channel, error::TryRecvError};

use crate::{
    Settings, command, mind,
    settings::{Ask, path_of},
};

const PATIENCE: Duration = Duration::from_secs(600);

/// Something that a model works on. It stops when this is dropped.
pub struct Building(Receiver<Result<String, String>>);

impl Building {
    /// The answer, once. None while it is not there yet.
    pub fn take(&mut self) -> Option<Result<String, String>> {
        match self.0.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Closed) => Some(Err("the model is gone".into())),
        }
    }
}

/// Asks what `[ask]` says. Without it, Claude Code does it if it is on this machine.
pub fn build(settings: Settings, about: String, talk: Vec<Turn>) -> Building {
    let (tell, answer) = channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        match runtime {
            Ok(runtime) => runtime.block_on(work(tell, settings.ask, &about, &talk)),
            Err(why) => _ = tell.send(Err(why.to_string())),
        }
    });
    Building(answer)
}

async fn work(
    mut tell: Sender<Result<String, String>>,
    ask: Option<Ask>,
    about: &str,
    talk: &[Turn],
) {
    let answer = async {
        match &ask {
            Some(ask) if ask.run.is_empty() => mind::build(ask, about, talk).await,
            Some(ask) => command::ask(&ask.run, about, talk).await,
            None if path_of("claude").is_some() => {
                command::ask(&CLAUDE.map(String::from), about, talk).await
            }
            None => Err(NOBODY.into()),
        }
    };
    let answer = tokio::select! {
        answer = tokio::time::timeout(PATIENCE, answer) => answer,
        // Nobody waits for it any more.
        () = tell.closed() => return,
    };
    let answer = answer.unwrap_or_else(|_| Err("it has taken too long".into()));
    _ = tell.send(answer);
}

const NOBODY: &str = "there is no language model yet. Set one in the part [ask] of \
                      ~/.config/lohko/host.toml, or install Claude Code";

/// It has no tools, and nothing of the folder or of other work is given to it.
const CLAUDE: [&str; 11] = [
    "claude",
    "-p",
    "--tools",
    "",
    "--system-prompt",
    "{about}",
    "--no-session-persistence",
    "--setting-sources",
    "",
    "--strict-mcp-config",
    "--disable-slash-commands",
];
