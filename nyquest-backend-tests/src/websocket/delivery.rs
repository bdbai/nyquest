use futures_util::SinkExt;
#[cfg(feature = "async-ws")]
use futures_util::StreamExt;
use nyquest::{websocket::WebSocketMessage, ClientBuilder};
use std::time::Duration;
use tokio::net::TcpListener;
#[cfg(feature = "async-ws")]
use tokio::time::timeout;
use tokio_tungstenite::{accept_async, tungstenite::Message};

const LIMIT: Duration = Duration::from_secs(3);

#[cfg(feature = "blocking-ws")]
fn run_blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(LIMIT) {
        Ok(result) => result,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("blocking websocket stalled"),
        Err(_) => std::panic::resume_unwind(worker.join().unwrap_err()),
    }
}

// Send more messages than fit in a bounded receive queue before draining it.
fn burst() -> impl Iterator<Item = WebSocketMessage> {
    (0..32u8).map(|n| {
        if n % 2 == 0 {
            WebSocketMessage::text(format!("item-{n}"))
        } else {
            WebSocketMessage::binary(vec![n; usize::from(n) + 1])
        }
    })
}

#[cfg(feature = "async-ws")]
#[tokio::test]
async fn websocket_async_preserves_order_across_buffered_sends() {
    super::init_ws_backend();
    timeout(LIMIT, async {
        let client = ClientBuilder::default().build_async().await.unwrap();
        let mut ws = client
            .connect_websocket(super::spawn_server().await, None)
            .await
            .unwrap();
        for message in burst() {
            ws.sender.feed(message).await.unwrap();
        }
        ws.sender.flush().await.unwrap();
        for expected in burst() {
            assert_eq!(ws.receiver.next().await.unwrap().unwrap(), expected);
        }
    })
    .await
    .expect("sending or draining the burst stalled");
}

#[cfg(feature = "blocking-ws")]
#[test]
fn websocket_blocking_preserves_order_across_buffered_sends() {
    super::init_ws_backend();
    let url = crate::TOKIO_RT.block_on(super::spawn_server());
    run_blocking(move || {
        let client = ClientBuilder::default().build_blocking().unwrap();
        let mut ws = client.connect_websocket(url, None).unwrap();
        for message in burst() {
            ws.sender.send(message).unwrap();
        }
        for expected in burst() {
            assert_eq!(ws.receiver.receive().unwrap(), expected);
        }
    });
}

#[cfg(feature = "blocking-ws")]
#[test]
fn websocket_blocking_ignores_pong_between_fragments() {
    use tokio_tungstenite::tungstenite::protocol::frame::{
        coding::{Data, OpCode},
        Frame,
    };

    super::init_ws_backend();
    // Fill the initial receive buffer, interleave a control frame, and
    // finish with a fragment large enough to require multiple reads.
    let payload: Vec<_> = (0..(128 * 1024 + 17)).map(|i| (i % 251) as u8).collect();
    let expected = WebSocketMessage::binary(payload.clone());
    let (url, sent) = crate::TOKIO_RT.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        let sent = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            ws.send(Message::Pong(vec![42].into())).await.unwrap();
            let mut first = payload;
            let rest = first.split_off(1024);
            ws.send(Message::Frame(Frame::message(
                first,
                OpCode::Data(Data::Binary),
                false,
            )))
            .await
            .unwrap();
            ws.send(Message::Pong(vec![43].into())).await.unwrap();
            ws.send(Message::Frame(Frame::message(
                rest,
                OpCode::Data(Data::Continue),
                true,
            )))
            .await
            .unwrap();
        });
        (url, sent)
    });
    let msg = run_blocking(move || {
        let client = ClientBuilder::default().build_blocking().unwrap();
        let mut ws = client.connect_websocket(url, None).unwrap();
        ws.receiver.receive().unwrap()
    });
    crate::TOKIO_RT.block_on(sent).unwrap();
    assert_eq!(msg, expected);
}

#[cfg(feature = "async-ws")]
#[tokio::test]
async fn websocket_async_close_flushes_pending_message() {
    super::init_ws_backend();
    timeout(LIMIT, async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        let peer = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            let first = ws.next().await.unwrap().unwrap();
            assert_eq!(first, Message::text("final"));
            let close = ws.next().await.unwrap().unwrap();
            let _ = ws.flush().await;
            close
        });
        let client = ClientBuilder::default().build_async().await.unwrap();
        let mut ws = client.connect_websocket(url, None).await.unwrap();
        ws.sender
            .feed(WebSocketMessage::text("final"))
            .await
            .unwrap();
        ws.sender.close().await.unwrap();
        let Message::Close(Some(frame)) = peer.await.unwrap() else {
            panic!("expected a close frame with a status code");
        };
        assert_eq!(u16::from(frame.code), 1000);
        assert!(frame.reason.is_empty());
    })
    .await
    .expect("closing the WebSocket stalled");
}
