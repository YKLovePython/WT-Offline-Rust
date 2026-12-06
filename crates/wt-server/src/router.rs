//! Hand each request to the service that accepts it. A request no service accepts is answered
//! with 404, so a missing part of the emulation is visible in the reply.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use crate::http::{Request, Response};

/// A Gaijin service emulated by the local server (one module each).
pub trait Service: Send + Sync {
    fn name(&self) -> &str;
    fn accepts(&self, request: &Request) -> bool;
    fn handle(&self, request: &Request) -> Response;
}

pub struct Router {
    services: Vec<Arc<dyn Service>>,
}

impl Router {
    pub fn new(services: Vec<Arc<dyn Service>>) -> Self {
        Self { services }
    }

    /// The service name and its answer; `none` and 404 when nothing accepts the request.
    pub fn route(&self, request: &Request) -> (&str, Response) {
        let Some(service) = self
            .services
            .iter()
            .find(|service| service.accepts(request))
        else {
            return (
                "none",
                Response::text(404, "no local server for this request"),
            );
        };
        // A panicking handler must not take the connection thread down without an answer.
        match catch_unwind(AssertUnwindSafe(|| service.handle(request))) {
            Ok(response) => (service.name(), response),
            Err(_) => (
                service.name(),
                Response::text(500, "local server error").closing(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Request;

    struct Echo(&'static str);

    impl Service for Echo {
        fn name(&self) -> &str {
            self.0
        }

        fn accepts(&self, _request: &Request) -> bool {
            true
        }

        fn handle(&self, request: &Request) -> Response {
            Response::text(200, request.path.clone())
        }
    }

    struct Boom;

    impl Service for Boom {
        fn name(&self) -> &str {
            "boom"
        }

        fn accepts(&self, _request: &Request) -> bool {
            true
        }

        fn handle(&self, _request: &Request) -> Response {
            panic!("handler failed")
        }
    }

    fn request(path: &str) -> Request {
        Request {
            method: "GET".to_string(),
            original_host: None,
            path: path.to_string(),
            query: Vec::new(),
            headers: Vec::new(),
            body: Vec::new(),
            version: "HTTP/1.1".to_string(),
        }
    }

    #[test]
    fn the_first_accepting_service_answers() {
        let router = Router::new(vec![Arc::new(Echo("first")), Arc::new(Boom)]);
        let (service, response) = router.route(&request("/x"));
        assert_eq!(service, "first");
        assert_eq!(response.body, b"/x");
    }

    #[test]
    fn no_service_gives_404() {
        let router = Router::new(Vec::new());
        let (service, response) = router.route(&request("/x"));
        assert_eq!(service, "none");
        assert_eq!(response.status, 404);
    }

    #[test]
    fn a_panic_becomes_500() {
        let router = Router::new(vec![Arc::new(Boom)]);
        let (service, response) = router.route(&request("/x"));
        assert_eq!(service, "boom");
        assert_eq!(response.status, 500);
    }
}
