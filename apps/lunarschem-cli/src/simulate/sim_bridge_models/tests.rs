// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Fails the test if the bridge ever reaches the network for a refused request.
struct NoNetwork;

impl Fetcher for NoNetwork {
    fn get(&self, url: &str, _limit: u64) -> Result<Reply, String> {
        Err(format!("unexpected request to {url}"))
    }
}

#[test]
fn the_bridge_refuses_addresses_the_user_did_not_list() {
    for body in [
        json!({ "url": "https://elsewhere.test/q.lib", "sources": ["models.example.org"] }),
        json!({ "url": "http://models.example.org/q.lib", "sources": ["models.example.org"] }),
        json!({ "url": "https://models.example.org/q.lib", "sources": [] }),
    ] {
        let (status, _, answer) =
            handle_model_fetch_request(body.to_string().as_bytes(), &NoNetwork);
        assert!(status == 422 || status == 503, "{status} {answer}");
        assert!(
            !answer.to_string().contains("unexpected request"),
            "the bridge fetched a refused address: {answer}"
        );
    }
    let (status, _, _) = handle_model_fetch_request(b"not json", &NoNetwork);
    assert_eq!(status, 400);
}
