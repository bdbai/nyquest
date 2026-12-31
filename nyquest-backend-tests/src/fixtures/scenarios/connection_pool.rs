use std::{net::SocketAddr, time::Duration};

use http_body_util::Full;
use hyper::{body::Bytes, Response};
use nyquest::Request;

#[test]
fn test_curl_connection_pool_is_scoped_to_multi_handle() {
    const PATH: &str = "/scenarios/curl/connection-pool";
    const PEER: &str = "x-test-peer";
    let _fixture = crate::add_hyper_fixture(PATH, |req| async move {
        let peer = req.extensions().get::<SocketAddr>().unwrap();
        // A 204 completes the transfer as soon as the headers arrive.
        let response = Response::builder()
            .status(204)
            .header(PEER, peer.to_string())
            .body(Full::new(Bytes::new()))
            .unwrap();
        (response, Ok(()))
    });
    let builder = crate::TOKIO_RT
        .block_on(crate::init_builder())
        .unwrap()
        .no_proxy()
        .request_timeout(Duration::from_secs(3));

    #[cfg(feature = "blocking")]
    {
        let client = builder.clone().build_blocking().unwrap();
        let get = || client.request(Request::get(PATH)).unwrap();
        let first = get().get_header(PEER).unwrap().pop().unwrap();
        let held = get();
        assert_eq!(held.get_header(PEER).unwrap().pop().unwrap(), first);
        // Holding the response keeps the first multi handle out of the client's slot.
        let other = get();
        assert_ne!(other.get_header(PEER).unwrap().pop().unwrap(), first);
    }

    #[cfg(feature = "async")]
    crate::TOKIO_RT.block_on(async {
        let client = builder.build_async().await.unwrap();
        let get = || client.request(Request::get(PATH));
        let first = get().await.unwrap().get_header(PEER).unwrap();
        assert_eq!(first.len(), 1);
        let second = get().await.unwrap();
        assert_eq!(second.get_header(PEER).unwrap(), first);
    });
}
