// SPDX-License-Identifier: MPL-2.0
//! Requests for live tables and stencil packs. Only `https://` is spoken, and
//! only with addresses on the public internet, also when a name leads elsewhere.
use rosoom_core::edit::{Fetch, LinkFault, Reply, is_public_ip};
use std::{io::Read, time::Duration};
use ureq::{
    Error,
    config::{AutoHeaderValue, Config},
    http::Uri,
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};

/// Looks names up and refuses those that lead to a private network. The
/// connection goes to the very addresses that were checked here.
#[derive(Debug, Default)]
struct PublicOnly(DefaultResolver);

impl Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let found = self.0.resolve(uri, config, timeout)?;
        if found.iter().all(|place| is_public_ip(place.ip())) {
            Ok(found)
        } else {
            Err(Error::Io(std::io::Error::other(NotPublic)))
        }
    }
}

/// A name that leads to a private network.
#[derive(Debug)]
struct NotPublic;

impl std::fmt::Display for NotPublic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not a public address")
    }
}

impl std::error::Error for NotPublic {}

/// The real network.
pub struct Web {
    agent: ureq::Agent,
}

impl Web {
    /// Give up on an answer after `limit`.
    pub fn new(limit: Duration) -> Self {
        let config = ureq::Agent::config_builder()
            .https_only(true)
            .user_agent(AutoHeaderValue::None)
            .proxy(None)
            // Each redirect is checked before it is followed.
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(limit))
            .timeout_connect(Some(limit.min(Duration::from_secs(15))))
            .build();
        Self {
            agent: ureq::Agent::with_parts(
                config,
                DefaultConnector::default(),
                PublicOnly::default(),
            ),
        }
    }
}

impl Default for Web {
    fn default() -> Self {
        Self::new(Duration::from_secs(30))
    }
}

fn fault(error: &Error) -> LinkFault {
    match error {
        Error::Timeout(_) => LinkFault::Timeout,
        Error::Io(error) => read_fault(error),
        Error::BadUri(_) | Error::RequireHttpsOnly(_) => LinkFault::Address,
        Error::LargeResponseHeader(..) => LinkFault::TooLarge,
        _ => LinkFault::Network,
    }
}

fn read_fault(error: &std::io::Error) -> LinkFault {
    let inside = error.get_ref();
    if inside.is_some_and(|error| error.is::<NotPublic>()) {
        return LinkFault::Private;
    }
    let late = inside
        .and_then(|error| error.downcast_ref::<Error>())
        .is_some_and(|error| matches!(error, Error::Timeout(_)));
    if late || error.kind() == std::io::ErrorKind::TimedOut {
        LinkFault::Timeout
    } else {
        LinkFault::Network
    }
}

impl Fetch for Web {
    fn get(
        &self,
        address: &str,
        headers: &[(&str, &str)],
        most: usize,
    ) -> Result<Reply, LinkFault> {
        let mut request = self.agent.get(address);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut answer = request.call().map_err(|error| fault(&error))?;
        let text = |name: &str| {
            let value = answer.headers().get(name)?;
            value.to_str().ok().map(str::to_owned)
        };
        let status = answer.status().as_u16();
        let kind = text("content-type").unwrap_or_default();
        let location = text("location");
        let mut body = Vec::new();
        // The body of an error is never used.
        if status == 200 || status == 203 {
            let most = most as u64;
            if answer.body().content_length().is_some_and(|len| len > most) {
                return Err(LinkFault::TooLarge);
            }
            let reader = answer.body_mut().as_reader();
            reader
                .take(most + 1)
                .read_to_end(&mut body)
                .map_err(|error| read_fault(&error))?;
            if body.len() as u64 > most {
                return Err(LinkFault::TooLarge);
            }
        }
        Ok(Reply {
            status,
            kind,
            location,
            body,
        })
    }
}
