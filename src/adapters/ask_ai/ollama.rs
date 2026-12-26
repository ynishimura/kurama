//! The models of an Ollama: which can write a text, where they run, and what one answers. No redirect is followed, and an Ollama on this computer is not asked through a proxy.

use std::time::Duration;

use futures_util::future::join_all;
use serde_json::{Value, json};
use url::{Host, Url};

use crate::adapters::http::ReqwestHttpClient;
use crate::domain::functions::model_context::context_for;
use crate::domain::types::asked_ai::{ModelPlace, OllamaModel};
use crate::domain::types::limits::ASK;
use crate::ports::{HttpClient, HttpRequest};

/// What Ollama itself takes for a model that says nothing of its context.
const DEFAULT_CONTEXT: usize = 4096;

/// The models that can write a text, in the order of Ollama's list. None where no
/// Ollama answers at once.
pub async fn find_models() -> Vec<OllamaModel> {
    let host = std::env::var("OLLAMA_HOST").unwrap_or_default();
    match read_address(&host) {
        Some(address) => models_at(&address).await.unwrap_or_default(),
        None => Vec::new(),
    }
}

/// `OLLAMA_HOST` as Ollama reads it: a port, a host, both, or a URL.
fn read_address(host: &str) -> Option<Url> {
    let host = host.trim();
    if host.contains("://") {
        return Url::parse(host).ok();
    }
    let (place, path) = host.split_once('/').unwrap_or((host, ""));
    let is_port = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let (name, port) = match place.rsplit_once(':') {
        Some((name, port)) if is_port(port) => (name, port),
        _ => (place, ""),
    };
    let name = if name.is_empty() { "127.0.0.1" } else { name };
    let port = if port.is_empty() { "11434" } else { port };
    Url::parse(&format!("http://{name}:{port}/{path}")).ok()
}

/// Whether the address is of this computer: it is not said of a name that a
/// server of names gives.
fn is_this_computer(address: &Url) -> bool {
    match address.host() {
        Some(Host::Domain(name)) => name == "localhost",
        // `OLLAMA_HOST=0.0.0.0` is for an Ollama that others may ask too.
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        None => false,
    }
}

async fn models_at(address: &Url) -> Result<Vec<OllamaModel>, String> {
    let limit = Duration::from_secs(ASK.find_secs);
    let ollama = Ollama::at(address.as_str().trim_end_matches('/'), limit)?;
    let list = ollama.call("GET", "/api/tags", None).await?;
    let models = list["models"].as_array().cloned().unwrap_or_default();
    let described = models.iter().map(|listed| ollama.describe(listed));
    Ok(join_all(described).await.into_iter().flatten().collect())
}

struct Ollama {
    address: String,
    origin: String,
    is_this_computer: bool,
    client: ReqwestHttpClient,
}

impl Ollama {
    fn at(address: &str, limit: Duration) -> Result<Self, String> {
        let url = Url::parse(address).map_err(|error| error.to_string())?;
        let is_this_computer = is_this_computer(&url);
        let client = match is_this_computer {
            true => ReqwestHttpClient::without_proxy(limit),
            false => ReqwestHttpClient::new(limit, false),
        };
        Ok(Self {
            address: address.to_owned(),
            origin: url.origin().ascii_serialization(),
            is_this_computer,
            client: client.map_err(|error| error.to_string())?,
        })
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let mut request = HttpRequest::new(method, format!("{}{path}", self.address));
        if let Some(body) = body {
            request = request
                .with_header("content-type", "application/json")
                .with_body(body.to_string().into_bytes());
        }
        request.max_response_bytes = Some(ASK.answer_bytes as u64);
        let response = self.client.send(request).await;
        let response = response.map_err(|error| error.to_string())?;
        let answer: Value = serde_json::from_slice(&response.body).unwrap_or_default();
        match (response.status, answer["error"].as_str()) {
            (200, _) => Ok(answer),
            (status, Some(error)) => Err(format!("{error} (HTTP {status})")),
            (status, None) => Err(format!("HTTP {status}")),
        }
    }

    /// The model of an entry of the list, if it can write a text. The list has no
    /// context, and that of an older Ollama does not say what a model can.
    async fn describe(&self, listed: &Value) -> Option<OllamaModel> {
        let name = listed["name"].as_str()?;
        let completes = |of: &Value| {
            let can = of["capabilities"].as_array()?;
            Some(can.iter().any(|can| can == "completion"))
        };
        if completes(listed) == Some(false) {
            return None;
        }
        let shown = self
            .call("POST", "/api/show", Some(json!({"model": name})))
            .await;
        let shown = shown.ok()?;
        completes(listed)
            .or(completes(&shown))
            .filter(|completes| *completes)?;
        let info = shown["model_info"].as_object();
        let mut info = info.into_iter().flatten();
        let context = info.find(|(key, _)| key.ends_with(".context_length"));
        let context = context.and_then(|(_, tokens)| tokens.as_u64());
        Some(OllamaModel {
            name: name.to_owned(),
            address: self.address.clone(),
            place: self.place_of(name, listed),
            context: context.map_or(DEFAULT_CONTEXT, |tokens| tokens as usize),
        })
    }

    /// Ollama hands the prompt of some models on to its cloud.
    fn place_of(&self, name: &str, listed: &Value) -> ModelPlace {
        let host = |key: &str| listed[key].as_str().filter(|text| !text.is_empty());
        let tag = name.rsplit_once(':').map_or("", |(_, tag)| tag);
        let is_of_the_cloud = tag == "cloud" || tag.ends_with("-cloud");
        match (host("remote_host"), host("remote_model")) {
            (Some(host), _) => ModelPlace::Cloud(host.to_owned()),
            (None, Some(_)) => ModelPlace::Cloud("ollama.com".into()),
            _ if is_of_the_cloud => ModelPlace::Cloud("ollama.com".into()),
            _ if self.is_this_computer => ModelPlace::ThisComputer,
            // Without a path and a password that a URL can have.
            _ => ModelPlace::Address(self.origin.clone()),
        }
    }
}

/// What the model says to `prompt`; the caller has the limit of the time.
pub async fn ask_model(model: &OllamaModel, prompt: &str) -> Result<String, String> {
    let context = context_for(prompt, model.context)
        .ok_or("the question is longer than the model has room for")?;
    let ollama = Ollama::at(&model.address, 2 * Duration::from_secs(ASK.answer_secs))?;
    let mut request = json!({
        "model": model.name,
        "prompt": prompt,
        "stream": false,
        "think": false,
        "options": {"num_ctx": context},
    });
    let mut answer = ollama
        .call("POST", "/api/generate", Some(request.clone()))
        .await;
    if answer.as_ref().is_err_and(|error| error.contains("think")) {
        // Some models always think, and refuse to be told not to.
        request.as_object_mut().expect("an object").remove("think");
        answer = ollama.call("POST", "/api/generate", Some(request)).await;
    }
    let answer = answer?;
    match answer["done_reason"].as_str() {
        Some("length") => Err("the answer is longer than the model has room for".into()),
        _ => Ok(answer["response"].as_str().unwrap_or_default().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    async fn answer(server: &MockServer, on: &str, asked: Value, template: ResponseTemplate) {
        let mock = match on {
            "/api/tags" => Mock::given(method("GET")),
            _ => Mock::given(method("POST")).and(body_json(asked)),
        };
        mock.and(path(on))
            .respond_with(template)
            .mount(server)
            .await;
    }

    fn json(body: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(body)
    }

    fn model(server: &MockServer) -> OllamaModel {
        OllamaModel {
            name: "gemma4:12b".into(),
            address: server.uri(),
            place: ModelPlace::ThisComputer,
            context: 131_072,
        }
    }

    #[test]
    fn ask_ai_ollama_host_is_read_as_ollama_reads_it() {
        for (host, address, is_here) in [
            ("", "http://127.0.0.1:11434/", true),
            ("localhost", "http://localhost:11434/", true),
            (":8080", "http://127.0.0.1:8080/", true),
            ("0.0.0.0", "http://0.0.0.0:11434/", true),
            ("[::1]:8080", "http://[::1]:8080/", true),
            ("[::1]", "http://[::1]:11434/", true),
            ("gpu", "http://gpu:11434/", false),
            (
                "192.0.2.1:8080/ollama",
                "http://192.0.2.1:8080/ollama",
                false,
            ),
            (
                "https://ollama.example.com",
                "https://ollama.example.com/",
                false,
            ),
            // It is whatever a server of names says.
            (
                "localhost.example.com",
                "http://localhost.example.com:11434/",
                false,
            ),
        ] {
            let read = read_address(host).unwrap();
            let found = (read.as_str(), is_this_computer(&read));
            assert_eq!(found, (address, is_here), "{host}");
        }
        assert_eq!(read_address("http://"), None);
    }

    #[tokio::test]
    async fn ask_ai_the_models_that_write_are_found_in_their_order() {
        let server = MockServer::start().await;
        let writes = json!(["completion", "tools"]);
        let models = json!({"models": [
            {"name": "embed:1", "capabilities": ["embedding"]},
            {"name": "b:7b", "capabilities": writes},
            {"name": "a:7b"},
            {"name": "old-embed:1"},
            {"name": "far:7b", "capabilities": writes,
             "remote_host": "https://cloud.example.com", "remote_model": "far"},
            {"name": "big:120b-cloud", "capabilities": writes},
        ]});
        answer(&server, "/api/tags", Value::Null, json(models)).await;
        for (name, shown) in [
            (
                "b:7b",
                json!({"model_info": {"b.context_length": 8192, "b.block_count": 1}}),
            ),
            ("a:7b", json!({"capabilities": writes})),
            ("old-embed:1", json!({"capabilities": ["embedding"]})),
            ("far:7b", json!({})),
            ("big:120b-cloud", json!({})),
        ] {
            answer(&server, "/api/show", json!({"model": name}), json(shown)).await;
        }
        let address = Url::parse(&server.uri()).unwrap();
        let found = models_at(&address).await.unwrap();
        let cloud = |host: &str| ModelPlace::Cloud(host.into());
        let expected = [
            ("b:7b", 8192, ModelPlace::ThisComputer),
            ("a:7b", DEFAULT_CONTEXT, ModelPlace::ThisComputer),
            (
                "far:7b",
                DEFAULT_CONTEXT,
                cloud("https://cloud.example.com"),
            ),
            ("big:120b-cloud", DEFAULT_CONTEXT, cloud("ollama.com")),
        ];
        let expected = expected.map(|(name, context, place)| OllamaModel {
            name: name.into(),
            address: server.uri(),
            place,
            context,
        });
        assert_eq!(found, expected);
    }

    /// The path of the URL and a password in it are not for the screen.
    #[test]
    fn ask_ai_another_computer_is_named() {
        let limit = Duration::from_secs(1);
        let ollama = Ollama::at("https://me:secret@gpu.example.com/ollama", limit).unwrap();
        let place = ollama.place_of("b:7b", &json!({"name": "b:7b", "remote_host": ""}));
        assert_eq!(place, ModelPlace::Address("https://gpu.example.com".into()));
    }

    /// One that takes the connection and says nothing.
    #[tokio::test]
    async fn ask_ai_a_silent_ollama_is_not_waited_for() {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", silent.local_addr().unwrap());
        let started = Instant::now();
        let found = models_at(&Url::parse(&address).unwrap()).await;
        assert!(found.is_err());
        let waited = started.elapsed().as_secs();
        assert!(
            (ASK.find_secs..ASK.find_secs + 10).contains(&waited),
            "{waited}"
        );
    }

    #[tokio::test]
    async fn ask_ai_a_model_gets_the_prompt_with_room_for_it() {
        let server = MockServer::start().await;
        let asked = json!({
            "model": "gemma4:12b", "prompt": "How many?", "stream": false, "think": false,
            "options": {"num_ctx": 4096},
        });
        let said = json!({"response": "SELECT 1", "done_reason": "stop"});
        answer(&server, "/api/generate", asked, json(said)).await;
        let said = ask_model(&model(&server), "How many?").await;
        assert_eq!(said.as_deref(), Ok("SELECT 1"));
        let mut small = model(&server);
        small.context = 100;
        let refused = ask_model(&small, "How many?").await.unwrap_err();
        assert!(refused.contains("longer than the model has room for"));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn ask_ai_a_model_that_always_thinks_is_asked_without_a_word_of_it() {
        let server = MockServer::start().await;
        let mut asked = json!({
            "model": "gemma4:12b", "prompt": "x", "stream": false, "think": false,
            "options": {"num_ctx": 4096},
        });
        let refused = json!({"error": "\"gemma4:12b\" does not support think value \"false\""});
        let refused = ResponseTemplate::new(400).set_body_json(refused);
        answer(&server, "/api/generate", asked.clone(), refused).await;
        asked.as_object_mut().unwrap().remove("think");
        let said = json!({"response": "SELECT 1", "done_reason": "stop"});
        answer(&server, "/api/generate", asked, json(said)).await;
        assert_eq!(
            ask_model(&model(&server), "x").await.as_deref(),
            Ok("SELECT 1")
        );
    }

    #[tokio::test]
    async fn ask_ai_a_model_fails_with_what_ollama_says() {
        let elsewhere = MockServer::start().await;
        for (template, why) in [
            (
                ResponseTemplate::new(404).set_body_json(json!({"error": "model not found"})),
                "model not found (HTTP 404)",
            ),
            (ResponseTemplate::new(502), "HTTP 502"),
            (
                ResponseTemplate::new(307).insert_header("location", elsewhere.uri()),
                "HTTP 307",
            ),
            (
                json(json!({"response": "SELECT", "done_reason": "length"})),
                "the answer is longer than the model has room for",
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(template)
                .mount(&server)
                .await;
            let refused = ask_model(&model(&server), "x").await.unwrap_err();
            assert_eq!(refused, why);
        }
        assert!(elsewhere.received_requests().await.unwrap().is_empty());
    }
}
