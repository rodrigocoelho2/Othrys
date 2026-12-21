//! Login com Discord (OAuth2, scope `identify`) e sessão num cookie assinado com HMAC.
//! Se o Discord não estiver configurado, o Othrys funciona em modo só leitura.

use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use tracing::warn;

use crate::state::{now, App};

const SESSION_COOKIE: &str = "othrys_session";
const STATE_COOKIE: &str = "othrys_oauth_state";
const SESSION_DAYS: i64 = 30;

#[derive(Serialize, Deserialize, Clone)]
pub struct Session {
    pub id: String,
    /// Nome de utilizador Discord (o @), para a lista de acesso.
    #[serde(default)]
    pub login: String,
    pub username: String,
    pub avatar: Option<String>,
    pub exp: i64,
}

fn sign(app: &App, payload: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(&app.cfg.session_secret).expect("hmac aceita qualquer tamanho");
    mac.update(payload.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

fn encode_session(app: &App, s: &Session) -> String {
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(s).unwrap_or_default());
    let sig = sign(app, &payload);
    format!("{payload}.{sig}")
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

pub fn current_user(app: &App, headers: &HeaderMap) -> Option<Session> {
    let raw = cookie(headers, SESSION_COOKIE)?;
    let (payload, sig) = raw.split_once('.')?;
    let mut mac = Hmac::<Sha256>::new_from_slice(&app.cfg.session_secret).ok()?;
    mac.update(payload.as_bytes());
    mac.verify_slice(&hex::decode(sig).ok()?).ok()?;
    let s: Session = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    let allowed = app.cfg.discord.as_ref().is_some_and(|d| d.allows(&s.id, &s.login));
    (s.exp > now() && allowed).then_some(s)
}

/// Para ver: com Discord ligado é preciso sessão; sem Discord qualquer um na rede vê (só leitura).
pub fn require_view(app: &App, headers: &HeaderMap) -> Result<Option<Session>, StatusCode> {
    match (&app.cfg.discord, current_user(app, headers)) {
        (None, _) => Ok(None),
        (Some(_), Some(s)) => Ok(Some(s)),
        (Some(_), None) => Err(StatusCode::UNAUTHORIZED),
    }
}

/// Para ficheiros e terminais (ler): é sempre preciso sessão Discord.
pub fn require_user(app: &App, headers: &HeaderMap) -> Result<Session, (StatusCode, &'static str)> {
    if app.cfg.discord.is_none() {
        return Err((StatusCode::FORBIDDEN, "set up Discord sign-in to use files and terminals"));
    }
    current_user(app, headers).ok_or((StatusCode::UNAUTHORIZED, "not signed in or session expired"))
}

/// Para mexer (ações): é sempre preciso sessão Discord.
pub fn require_admin(app: &App, headers: &HeaderMap) -> Result<Session, (StatusCode, &'static str)> {
    if app.cfg.discord.is_none() {
        return Err((StatusCode::FORBIDDEN, "set up Discord sign-in to use actions"));
    }
    // O header obriga a um pedido feito pelo próprio frontend (protege contra CSRF).
    if headers.get("x-othrys").is_none() {
        return Err((StatusCode::FORBIDDEN, "request is missing the X-Othrys header"));
    }
    current_user(app, headers).ok_or((StatusCode::UNAUTHORIZED, "not signed in or session expired"))
}

fn cookie_header(base: &str, name: &str, value: &str, max_age: i64, path: &str) -> String {
    let secure = if base.starts_with("https://") { "; Secure" } else { "" };
    format!("{name}={value}; Path={path}; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}")
}

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/login", get(login))
        .route("/callback", get(callback))
        .route("/logout", post(logout))
}

fn redirect_uri(base: &str) -> String {
    format!("{base}/auth/callback")
}

async fn login(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let base = app.cfg.public_url_for(&headers);
    let Some(d) = &app.cfg.discord else {
        return (StatusCode::NOT_FOUND, "Discord sign-in is not configured").into_response();
    };
    let state = hex::encode(rand::random::<[u8; 16]>());
    let mut url = url::Url::parse("https://discord.com/oauth2/authorize").expect("url fixo");
    url.query_pairs_mut()
        .append_pair("client_id", &d.client_id)
        .append_pair("response_type", "code")
        .append_pair("scope", "identify")
        .append_pair("redirect_uri", &redirect_uri(&base))
        .append_pair("state", &state)
        .append_pair("prompt", "none");
    (
        [(header::SET_COOKIE, cookie_header(&base, STATE_COOKIE, &state, 600, "/auth"))],
        Redirect::to(url.as_str()),
    )
        .into_response()
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct DiscordUser {
    id: String,
    username: String,
    global_name: Option<String>,
    avatar: Option<String>,
}

async fn callback(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<CallbackQuery>) -> Response {
    let Some(d) = &app.cfg.discord else { return StatusCode::NOT_FOUND.into_response() };
    let base = app.cfg.public_url_for(&headers);
    if let Some(e) = q.error {
        return (StatusCode::BAD_REQUEST, format!("Discord refused: {e}")).into_response();
    }
    let (Some(code), Some(state)) = (q.code, q.state) else {
        return (StatusCode::BAD_REQUEST, "incomplete request").into_response();
    };
    if cookie(&headers, STATE_COOKIE) != Some(state.as_str()) {
        return (StatusCode::BAD_REQUEST, "invalid OAuth state; try signing in again").into_response();
    }

    let http = reqwest::Client::new();
    let token = http
        .post("https://discord.com/api/oauth2/token")
        .form(&[
            ("client_id", d.client_id.as_str()),
            ("client_secret", d.client_secret.as_str()),
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect_uri(&base).as_str()),
        ])
        .send()
        .await
        .and_then(|r| r.error_for_status());
    let token: TokenResponse = match token {
        Ok(r) => match r.json().await {
            Ok(t) => t,
            Err(e) => return bad_gateway(e),
        },
        Err(e) => return bad_gateway(e),
    };
    let user: DiscordUser = match http
        .get("https://discord.com/api/users/@me")
        .bearer_auth(&token.access_token)
        .send()
        .await
        .and_then(|r| r.error_for_status())
    {
        Ok(r) => match r.json().await {
            Ok(u) => u,
            Err(e) => return bad_gateway(e),
        },
        Err(e) => return bad_gateway(e),
    };

    if !d.allows(&user.id, &user.username) {
        warn!(id = %user.id, user = %user.username, "Discord sign-in refused: not on the allow list");
        app.log(None, "warn", &format!("sign-in refused for {} ({})", user.username, user.id), None);
        return (StatusCode::FORBIDDEN, format!("The Discord account {} (ID {}) is not allowed. Add the ID to OTHRYS_DISCORD_ALLOWED_IDS.", user.username, user.id)).into_response();
    }

    let login = user.username.clone();
    let name = user.global_name.unwrap_or(user.username);
    let session = Session {
        login,
        avatar: user.avatar.map(|a| format!("https://cdn.discordapp.com/avatars/{}/{a}.png?size=64", user.id)),
        id: user.id,
        username: name.clone(),
        exp: now() + SESSION_DAYS * 86_400,
    };
    app.log(None, "info", &format!("{name} signed in"), Some(&name));
    let mut resp = Redirect::to("/").into_response();
    let h = resp.headers_mut();
    h.append(header::SET_COOKIE, cookie_header(&base, SESSION_COOKIE, &encode_session(&app, &session), SESSION_DAYS * 86_400, "/").parse().expect("cookie"));
    h.append(header::SET_COOKIE, cookie_header(&base, STATE_COOKIE, "", 0, "/auth").parse().expect("cookie"));
    resp
}

fn bad_gateway(e: reqwest::Error) -> Response {
    warn!("error talking to Discord: {e}");
    (StatusCode::BAD_GATEWAY, "could not reach Discord").into_response()
}

async fn logout(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let base = app.cfg.public_url_for(&headers);
    ([(header::SET_COOKIE, cookie_header(&base, SESSION_COOKIE, "", 0, "/"))], Redirect::to("/")).into_response()
}
