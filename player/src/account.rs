//! Native account overlay. Only the player knows the configured origin and
//! the login bearer. The wire gets a one-use room ticket for restricted games.
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::{io::Cursor, process::Command, sync::mpsc, time::Duration};

pub enum Change {
    Join {
        link: String,
        ticket: Option<String>,
    },
    Stopped,
}

pub struct Account {
    origin: String,
    token: String,
    name: String,
    picture: Option<egui::TextureHandle>,
    claim: String,
    code: String,
    active: Option<String>,
    invitation: Option<String>,
    clipboard: Option<arboard::Clipboard>,
    menu: bool,
    confirm: bool,
    message: String,
    room: Option<Value>,
    games: Vec<Value>,
    job: Option<mpsc::Receiver<Result<Reply, u16>>>,
}

enum Reply {
    Login(String),
    SignedIn(String, String, Option<egui::ColorImage>),
    SignedOut,
    Games(Vec<Value>),
    Created(String),
    Joined(Option<String>),
    Admin(Value),
    Stopped,
}

fn socket(origin: &str, invitation: &str) -> Option<(String, String)> {
    let mut url = Url::parse(invitation).ok()?;
    if url.origin().ascii_serialization() == origin && url.path() == "/app.html" {
        let hash = url.fragment()?.to_owned();
        url.set_query(Some(&hash));
        let (_, link) = url.query_pairs().find(|(k, _)| k == "visit")?;
        url = Url::parse(&link).ok()?;
    }
    let id = url
        .path()
        .strip_prefix("/rooms/")?
        .strip_suffix("/socket")?;
    if url.origin().ascii_serialization() != origin.replacen("https:", "wss:", 1)
        || url.scheme() != "wss"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment()?.is_empty()
        || url.query().is_some()
        || id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some((url.to_string(), id.to_owned()))
}

impl Account {
    /// The origin comes from trusted player settings, never from an invitation.
    pub fn new(origin: &str, invitation: Option<&str>) -> Result<Self, String> {
        if !origin.starts_with("https://")
            || Url::parse(origin)
                .map(|u| u.origin().ascii_serialization())
                .as_deref()
                != Ok(origin)
        {
            return Err("Configure an HTTPS room server origin".into());
        }
        let mut account = Self {
            origin: origin.into(),
            name: String::new(),
            token: String::new(),
            picture: None,
            code: String::new(),
            claim: String::new(),
            active: None,
            invitation: None,
            clipboard: None,
            menu: false,
            confirm: false,
            message: String::new(),
            room: None,
            games: vec![],
            job: None,
        };
        if let Some(invite) = invitation {
            account.join(invite)?;
        }
        Ok(account)
    }

    fn join(&mut self, invite: &str) -> Result<(), String> {
        let (link, id) = socket(&self.origin, invite).ok_or("Invitation for a different server")?;
        self.invitation = Some(link);
        self.request(format!("/rooms/{id}/join"), Some(json!({})));
        Ok(())
    }

    fn request(&mut self, path: String, data: Option<Value>) {
        if self.job.is_some() {
            return;
        }
        self.message.clear();
        let (send, receive) = mpsc::channel();
        self.job = Some(receive);
        let token = self.token.clone();
        let origin = self.origin.clone();
        std::thread::spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| 0u16)
                .and_then(|rt| rt.block_on(call(origin, token, path, data)));
            let _ = send.send(result);
        });
    }

    fn signed_out(&mut self) {
        self.token.clear();
        self.claim.clear();
        self.code.clear();
        self.picture = None;
        self.name.clear();
        self.room = None;
        self.games.clear();
        self.confirm = false;
    }

    fn receive(&mut self, ctx: &egui::Context) -> Option<Change> {
        use mpsc::TryRecvError;
        let result = match self.job.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(0),
            Ok(result) => result,
        };
        self.job = None;
        match result {
            Err(status) => {
                self.menu = true;
                self.room = None;
                self.confirm = false;
                self.message = match status {
                    401 => {
                        self.signed_out();
                        "Sign in with Kota to continue."
                    }
                    403 if !self.claim.is_empty() => "Check the code or start sign-in again.",
                    403 => "Only the owner can manage this game.",
                    202 => "Finish signing in in your browser.",
                    _ => "Could not reach this game. Try again.",
                }
                .into();
            }
            Ok(Reply::Login(claim)) => self.claim = claim,
            Ok(Reply::SignedIn(token, name, image)) => {
                self.signed_out();
                self.token = token;
                self.name = name;
                self.picture =
                    image.map(|pixels| ctx.load_texture("Kota", pixels, Default::default()));
                if let Some(link) = self.invitation.clone() {
                    let _ = self.join(&link);
                }
            }
            Ok(Reply::SignedOut) => {
                self.signed_out();
                self.menu = false;
            }
            Ok(Reply::Games(games)) => self.games = games,
            Ok(Reply::Created(invite)) => {
                if let Err(message) = self.join(&invite) {
                    self.message = message;
                }
            }
            Ok(Reply::Joined(ticket)) => {
                let link = self.invitation.take()?;
                self.active = Some(socket(&self.origin, &link)?.1);
                self.menu = false;
                self.games.clear();
                return Some(Change::Join { link, ticket });
            }
            Ok(Reply::Admin(room)) => {
                self.room = Some(room);
                self.confirm = false;
            }
            Ok(Reply::Stopped) => {
                self.active = None;
                self.room = None;
                self.menu = false;
                return Some(Change::Stopped);
            }
        }
        None
    }

    pub fn pending(&self) -> bool {
        self.job.is_some()
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Change> {
        let change = self.receive(ctx);
        egui::Area::new("Kota account".into())
            .fixed_pos((12., 12.))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(260.);
                    let guest = self.token.is_empty();
                    let button = if let Some(image) = &self.picture {
                        egui::Button::image((image.id(), egui::vec2(34., 34.)))
                    } else {
                        egui::Button::new(if guest {
                            "Kota ↗".into()
                        } else {
                            self.name.chars().next().unwrap_or('K').to_string()
                        })
                    };
                    if ui
                        .add_enabled(!self.pending(), button.min_size(egui::vec2(40., 40.)))
                        .on_hover_text(if guest {
                            "Sign in with Kota"
                        } else {
                            "Account menu"
                        })
                        .clicked()
                    {
                        self.menu = !self.menu;
                        self.room = None;
                        self.games.clear();
                        self.message.clear();
                        if self.menu && guest && self.claim.is_empty() {
                            self.login();
                        } else if self.menu
                            && let Some(id) = &self.active
                        {
                            self.request(format!("/rooms/{id}"), None);
                        }
                    }
                    if !self.menu {
                        return;
                    }
                    ui.separator();
                    if self.pending() {
                        ui.spinner();
                        return;
                    }
                    if !self.message.is_empty() {
                        ui.label(&self.message);
                    }
                    if guest {
                        if self.claim.is_empty() {
                            if ui.button("Sign in with Kota").clicked() {
                                self.login();
                            }
                        } else {
                            ui.label("Enter the six digits from your browser.");
                            ui.add(egui::TextEdit::singleline(&mut self.code).char_limit(6));
                            let valid = self.code.len() == 6
                                && self.code.bytes().all(|b| b.is_ascii_digit());
                            if ui
                                .add_enabled(valid, egui::Button::new("Finish sign-in"))
                                .clicked()
                            {
                                self.request(
                                    "/auth/finish".into(),
                                    Some(json!({"claim": self.claim, "code": self.code})),
                                );
                            }
                            if ui.button("Cancel").clicked() {
                                self.signed_out();
                                self.menu = false;
                            }
                        }
                        return;
                    }
                    ui.strong(&self.name);
                    if let Some(id) = self.active.clone() {
                        if let Some(room) = &self.room {
                            ui.heading("Admin panel");
                            if ui.button("Copy invite link").clicked() {
                                let link = text(room, "invite");
                                if self.clipboard.is_none() {
                                    self.clipboard = arboard::Clipboard::new().ok();
                                }
                                self.message = if self
                                    .clipboard
                                    .as_mut()
                                    .is_some_and(|c| c.set_text(link.clone()).is_ok())
                                {
                                    "Invite copied.".into()
                                } else {
                                    link
                                };
                            }
                            ui.label(if room["rosterAvailable"] == false {
                                "Player list unavailable"
                            } else {
                                "Players"
                            });
                            egui::ScrollArea::vertical()
                                .max_height(160.)
                                .show(ui, |ui| {
                                    for player in room["players"].as_array().into_iter().flatten() {
                                        ui.label(text(player, "name"));
                                    }
                                });
                            if ui.button("Refresh").clicked() {
                                self.request(format!("/rooms/{id}"), None);
                            }
                            if self.confirm {
                                if ui.button("Stop for everyone").clicked() {
                                    self.request(format!("/rooms/{id}/stop"), Some(json!({})));
                                }
                                if ui.button("Cancel").clicked() {
                                    self.confirm = false;
                                }
                            } else if ui.button("Stop game").clicked() {
                                self.confirm = true;
                            }
                        }
                    } else if self.games.is_empty() {
                        if ui.button("Host a game").clicked() {
                            self.request("/games".into(), None);
                        }
                    } else {
                        for game in &self.games {
                            if ui.button(text(game, "name")).clicked() {
                                self.request("/rooms".into(), Some(json!({"game":game["id"]})));
                                break;
                            }
                        }
                    }
                    if ui.button("Log out").clicked() {
                        self.request("/auth/logout".into(), Some(json!({})));
                    }
                });
            });
        change
    }

    fn login(&mut self) {
        self.request("/auth/start".into(), Some(json!({"native": true})));
    }
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().into()
}

async fn call(
    origin: String,
    token: String,
    path: String,
    data: Option<Value>,
) -> Result<Reply, u16> {
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| 0u16)?;
    let url = origin + &path;
    let mut request = match data {
        Some(body) => client.post(url).json(&body),
        None => client.get(url),
    };
    if !token.is_empty() {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.map_err(|_| 0u16)?;
    let status = response.status().as_u16();
    if status != 200 && status != 204 {
        return Err(status);
    }
    if path == "/auth/logout" {
        return Ok(Reply::SignedOut);
    }
    let info: Value = response.json().await.map_err(|_| 0u16)?;
    Ok(match path.as_str() {
        "/auth/start" => {
            let url = Url::parse(&text(&info, "url")).map_err(|_| 0u16)?;
            if url.scheme() != "https" {
                return Err(0);
            }
            #[cfg(target_os = "windows")]
            let mut open = {
                let mut c = Command::new("rundll32");
                c.arg("url.dll,FileProtocolHandler");
                c
            };
            #[cfg(not(target_os = "windows"))]
            let mut open = Command::new(if cfg!(target_os = "macos") {
                "open"
            } else {
                "xdg-open"
            });
            if !open.arg(url.as_str()).status().is_ok_and(|s| s.success()) {
                return Err(0);
            }
            Reply::Login(text(&info, "claim"))
        }
        "/auth/finish" => {
            let person = &info["person"];
            let picture = avatar(&client, text(person, "picture")).await;
            Reply::SignedIn(text(&info, "session"), text(person, "name"), picture)
        }
        "/games" => Reply::Games(info.as_array().cloned().unwrap_or_default()),
        "/rooms" => Reply::Created(text(&info, "invite")),
        _ if path.ends_with("/join") => {
            let ticket = info["ticket"].as_str().map(str::to_owned);
            if info["requiresLogin"] == true && ticket.is_none() {
                return Err(401);
            }
            Reply::Joined(ticket)
        }
        _ if path.ends_with("/stop") => Reply::Stopped,
        _ => Reply::Admin(info),
    })
}

async fn avatar(client: &Client, url: String) -> Option<egui::ColorImage> {
    if !url.starts_with("https://") {
        return None;
    }
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .ok()?;
    let mut bytes: Vec<u8> = vec![];
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 2 << 20 {
            return None;
        }
        bytes.extend(chunk);
    }
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size().filter(|len| *len <= 4 << 20)?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    let size = [frame.width as usize, frame.height as usize];
    match frame.color_type {
        png::ColorType::Rgba => Some(egui::ColorImage::from_rgba_unmultiplied(
            size,
            &pixels[..frame.buffer_size()],
        )),
        png::ColorType::Rgb => Some(egui::ColorImage::from_rgb(
            size,
            &pixels[..frame.buffer_size()],
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_configured_room_can_receive_a_ticket() {
        let origin = "https://play.test:444";
        let invite = "https://play.test:444/app.html#visit=wss%3A%2F%2Fplay.test%3A444%2Frooms%2Fmy-room%2Fsocket%23secret";
        let (link, id) = socket(origin, invite).unwrap();
        assert_eq!(id, "my-room");
        assert_eq!(link, "wss://play.test:444/rooms/my-room/socket#secret");
        for bad in [
            link.replace("wss:", "ws:"),
            link.replace(":444", ""),
            link.replace("play.", "bad."),
            link.replace("my-room", ".."),
            link.replace("#secret", ""),
        ] {
            assert!(socket(origin, &bad).is_none());
        }
    }
}
