//! 端到端：启动 mock 上游（OpenAI 兼容）+ 本地代理，发送 Anthropic
//! Messages 请求，验证代理把上行转成 OpenAI、下行转回 Anthropic。

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};

/// 启动一个返回固定 OpenAI 响应的 mock 上游。
/// `captured` 记录收到的上行请求体（供测试断言）。
async fn start_mock_upstream(
    captured: Arc<Mutex<Value>>,
) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let captured = captured.clone();
            tokio::spawn(async move {
                let io = TokioIo::new(stream);
                let svc = service_fn(move |req: Request<Incoming>| {
                    let captured = captured.clone();
                    async move {
                        let path = req.uri().path().to_string();
                        // 读请求体（验证上行是 OpenAI 格式）。
                        let body = req
                            .into_body()
                            .collect()
                            .await
                            .map(|b| b.to_bytes().to_vec())
                            .unwrap_or_default();
                        let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                        *captured.lock().unwrap() = parsed.clone();
                        // mock 上游返回固定 OpenAI 响应。
                        let resp_body = if path == "/v1/chat/completions" {
                            json!({
                                "id": "chatcmpl-mock",
                                "object": "chat.completion",
                                "choices": [{
                                    "index": 0,
                                    "message": {"role": "assistant", "content": "来自上游"},
                                    "finish_reason": "stop",
                                }],
                                "usage": {"prompt_tokens": 3, "completion_tokens": 4},
                            })
                        } else {
                            json!({"error": "not found"})
                        };
                        let body = Full::new(Bytes::from(resp_body.to_string()));
                        Ok::<_, Infallible>(
                            Response::builder()
                                .status(StatusCode::OK)
                                .body(body)
                                .unwrap(),
                        )
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, svc)
                    .await;
            });
        }
    });
    addr
}

/// 向本地代理发一个 Anthropic Messages 请求，返回 (状态码, 响应体)。
async fn post_anthropic(addr: SocketAddr) -> (StatusCode, String) {
    let client = hyper_util::client::legacy::Client::builder(TokioExecutor::new()).build_http();
    let uri = format!("http://{addr}/v1/messages");
    let req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(
            json!({
                "model": "claude-sonnet-4-5",
                "max_tokens": 64,
                "system": "系统提示",
                "messages": [{"role": "user", "content": "你好"}],
            })
            .to_string(),
        )))
        .unwrap();
    let resp = client.request(req).await.unwrap();
    let status = resp.status();
    let body = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, String::from_utf8_lossy(&body).to_string())
}

    #[tokio::test]
    async fn proxy_converts_anthropic_to_openai_and_back() {
        let captured = Arc::new(Mutex::new(Value::Null));
        let upstream_addr = start_mock_upstream(captured.clone()).await;
        let upstream = ns_proxy::Upstream::new(format!("http://{upstream_addr}/v1"), "sk-mock");
        let config = ns_proxy::ProxyConfig::new(upstream);
        let (listener, proxy_addr) = ns_proxy::bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap();
        tokio::spawn(ns_proxy::serve_listener(listener, config, None));

        let (status, body) = post_anthropic(proxy_addr).await;
        assert_eq!(status, StatusCode::OK);
        let parsed: Value = serde_json::from_str(&body).unwrap();
        // 下行是 Anthropic 格式。
        assert_eq!(parsed["type"], "message");
        assert_eq!(parsed["content"][0]["text"], "来自上游");
        assert_eq!(parsed["model"], "claude-sonnet-4-5");
        // usage 映射：prompt_tokens→input_tokens, completion_tokens→output_tokens。
        assert_eq!(parsed["usage"]["input_tokens"], 3);
        assert_eq!(parsed["usage"]["output_tokens"], 4);
        // mock 上游收到的上行是 OpenAI 格式（system 折叠为首条消息）。
        let upstream_req = captured.lock().unwrap().clone();
        assert_eq!(upstream_req["model"], "claude-sonnet-4-5");
        assert_eq!(upstream_req["messages"][0]["role"], "system");
        assert_eq!(upstream_req["messages"][0]["content"], "系统提示");
        assert_eq!(upstream_req["messages"][1]["content"], "你好");
    }

    #[tokio::test]
    async fn proxy_fails_over_to_second_upstream() {
        // 第一个上游不可达（死端口），第二个是正常 mock。
        let captured = Arc::new(Mutex::new(Value::Null));
        let upstream_addr = start_mock_upstream(captured.clone()).await;
        let dead = ns_proxy::Upstream::new("http://127.0.0.1:9", "sk");
        let healthy =
            ns_proxy::Upstream::new(format!("http://{upstream_addr}/v1"), "sk-mock");
        let config = ns_proxy::ProxyConfig::with_queue(vec![dead, healthy]);
        let (listener, proxy_addr) = ns_proxy::bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap();
        tokio::spawn(ns_proxy::serve_listener(listener, config, None));

        let (status, body) = post_anthropic(proxy_addr).await;
        assert_eq!(status, StatusCode::OK);
        let parsed: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["content"][0]["text"], "来自上游");
        // 成功请求最终落到第二个上游。
        assert_eq!(captured.lock().unwrap()["model"], "claude-sonnet-4-5");
    }

    #[tokio::test]
    async fn proxy_rectifies_thinking_and_logs() {
        let captured = Arc::new(Mutex::new(Value::Null));
        let upstream_addr = start_mock_upstream(captured.clone()).await;
        let upstream =
            ns_proxy::Upstream::new(format!("http://{upstream_addr}/v1"), "sk-mock");
        let log = Arc::new(ns_proxy::RequestLog::new(100));
        let config = ns_proxy::ProxyConfig::with_queue(vec![upstream])
            .with_log(log.clone(), "claude")
            .with_rectify(false, ns_proxy::ImageMode::Drop);
        let (listener, proxy_addr) = ns_proxy::bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap();
        tokio::spawn(ns_proxy::serve_listener(listener, config, None));

        // 带 thinking 参数 + 图像块的 Anthropic 请求。
        let client = hyper_util::client::legacy::Client::builder(TokioExecutor::new()).build_http();
        let uri = format!("http://{proxy_addr}/v1/messages");
        let req = hyper::Request::builder()
            .method(hyper::Method::POST)
            .uri(uri)
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(
                json!({
                    "model": "claude-sonnet-4-5",
                    "max_tokens": 64,
                    "thinking": {"type": "enabled", "budget_tokens": 100},
                    "messages": [{"role": "user", "content": [
                        {"type": "thinking", "thinking": "思考"},
                        {"type": "text", "text": "hi"},
                        {"type": "image", "source": {"type": "base64", "data": "x"}},
                    ]}],
                })
                .to_string(),
            )))
            .unwrap();
        let resp = client.request(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // 上游收到的上行已整流：无 thinking 顶层参数、无 thinking 块、无图像块。
        let upstream_req = captured.lock().unwrap().clone();
        assert!(upstream_req.get("thinking").is_none());
        let content = upstream_req["messages"][0]["content"].as_str().unwrap();
        assert_eq!(content, "hi");
        // 请求日志记录了这条。
        let snap = log.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].tool, "claude");
        assert_eq!(snap[0].requested_model, "claude-sonnet-4-5");
        assert!(snap[0].ok);
    }

/// 启动一个流式 SSE mock 上游（OpenAI Chat 兼容）：
/// 立即发送第一个分块，等待 400ms 后发送第二个分块与 [DONE]，用于验证代理**增量**转发。
async fn start_streaming_mock_upstream() -> SocketAddr {
    use futures_util::stream;
    use http_body_util::StreamBody;
    use hyper::body::Frame;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let io = TokioIo::new(stream);
                let svc = service_fn(|_req: Request<Incoming>| async move {
                    let first = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"},\"finish_reason\":null}]}\n\n";
                    let second = "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
                    let s = stream::unfold(0u8, move |step| {
                        let first = first.to_string();
                        let second = second.to_string();
                        async move {
                            match step {
                                0 => Some((
                                    Ok::<_, Infallible>(Frame::data(Bytes::from(first))),
                                    1,
                                )),
                                1 => {
                                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                                    Some((Ok(Frame::data(Bytes::from(second))), 2))
                                }
                                _ => None,
                            }
                        }
                    });
                    Ok::<_, Infallible>(
                        Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", "text/event-stream")
                            .body(StreamBody::new(s))
                            .unwrap(),
                    )
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, svc)
                    .await;
            });
        }
    });
    addr
}

#[tokio::test]
async fn proxy_streams_sse_incrementally() {
    let upstream_addr = start_streaming_mock_upstream().await;
    let upstream = ns_proxy::Upstream::new(format!("http://{upstream_addr}/v1"), "sk-mock")
        .with_format("openai_chat");
    let config = ns_proxy::ProxyConfig::new(upstream);
    let (listener, proxy_addr) = ns_proxy::bind("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    tokio::spawn(ns_proxy::serve_listener(listener, config, None));

    let client = hyper_util::client::legacy::Client::builder(TokioExecutor::new()).build_http();
    let req = hyper::Request::builder()
        .method(hyper::Method::POST)
        .uri(format!("http://{proxy_addr}/v1/messages"))
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(
            json!({
                "model": "claude-sonnet-4-5",
                "max_tokens": 64,
                "stream": true,
                "messages": [{"role": "user", "content": "hi"}],
            })
            .to_string(),
        )))
        .unwrap();
    let started = std::time::Instant::now();
    let resp = client.request(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert!(content_type.contains("text/event-stream"), "content-type={content_type}");

    // 逐帧读取响应体：第一个 Anthropic SSE 帧应在 400ms 延迟之前到达（增量转发，非全缓冲）。
    let mut body = resp.into_body();
    let mut first_frame_at: Option<std::time::Duration> = None;
    let mut all = String::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.unwrap();
        if let Some(data) = frame.data_ref() {
            if first_frame_at.is_none() && !data.is_empty() {
                first_frame_at = Some(started.elapsed());
            }
            all.push_str(&String::from_utf8_lossy(data));
        }
    }
    let first_at = first_frame_at.expect("未收到任何响应帧");
    assert!(
        first_at < std::time::Duration::from_millis(350),
        "首帧到达过晚（{first_at:?}），疑似全缓冲：{all}"
    );
    assert!(all.contains("event: message_start"), "缺少 message_start: {all}");
    assert!(all.contains("\"text\":\"Hel\""), "缺少第一段内容: {all}");
    assert!(all.contains("\"text\":\"lo\""), "缺少第二段内容: {all}");
    assert!(all.contains("event: message_stop"), "缺少 message_stop: {all}");
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(350),
        "总耗时过短，上游延迟未生效"
    );
}
