//! HTTP through Godot's `HTTPRequest` nodes (TLS and certificates come with the engine, the same
//! on Linux, Windows and Quest). A [`HttpLane`] owns a few request nodes and a queue: requests
//! wait until a node is free, and finished ones are collected by [`HttpLane::poll`] each frame.
//! The completion signal only pushes into a shared list, so no handler runs while the owner is
//! borrowed (the same pattern as the menu buttons).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use godot::classes::{HttpRequest, Node};
use godot::global::Error as GdError;
use godot::prelude::*;

use super::beatsaver::{describe_failure, USER_AGENT};

#[derive(Debug, Clone)]
struct Request<T> {
    tag: T,
    url: String,
    /// Stream the body to this file instead of memory.
    to_file: Option<String>,
}

#[derive(Debug)]
pub struct Response<T> {
    pub tag: T,
    /// The body (empty for downloads to a file), or what went wrong.
    pub result: Result<Vec<u8>, String>,
}

struct Slot<T> {
    node: Gd<HttpRequest>,
    busy: Option<Request<T>>,
}

type Finished = Rc<RefCell<Vec<(usize, i64, i64, PackedByteArray)>>>;

pub struct HttpLane<T> {
    slots: Vec<Slot<T>>,
    queue: VecDeque<Request<T>>,
    finished: Finished,
    /// Who the requests go to, for error messages.
    server: &'static str,
}

impl<T: Clone + PartialEq> HttpLane<T> {
    /// `slots` request nodes under `parent`. `timeout` in seconds (0 = none); `body_limit` in bytes.
    pub fn new(parent: &mut Gd<Node>, name: &str, slots: usize, timeout: f64, body_limit: i32) -> Self {
        let finished: Finished = Rc::default();
        let slots = (0..slots)
            .map(|k| {
                let mut node = HttpRequest::new_alloc();
                node.set_name(&format!("{name}{k}"));
                node.set_use_threads(true);
                node.set_timeout(timeout);
                node.set_body_size_limit(body_limit);
                node.set_max_redirects(4);
                let f = finished.clone();
                node.signals().request_completed().connect(
                    move |result: i64, code: i64, _headers: PackedStringArray, body: PackedByteArray| {
                        f.borrow_mut().push((k, result, code, body));
                    },
                );
                parent.add_child(&node);
                Slot { node, busy: None }
            })
            .collect();
        Self { slots, queue: VecDeque::new(), finished, server: "BeatSaver" }
    }

    /// Name the server in error messages (default "BeatSaver").
    pub fn with_server(mut self, server: &'static str) -> Self {
        self.server = server;
        self
    }

    /// Fetch `url` into memory.
    pub fn get(&mut self, tag: T, url: &str) {
        self.queue.push_back(Request { tag, url: url.to_string(), to_file: None });
    }

    /// Fetch `url` into the file `path` (`user://…`).
    pub fn download(&mut self, tag: T, url: &str, path: &str) {
        self.queue.push_back(Request { tag, url: url.to_string(), to_file: Some(path.to_string()) });
    }

    /// Queued or running.
    pub fn is_pending(&self, tag: &T) -> bool {
        self.queue.iter().any(|r| &r.tag == tag) || self.slots.iter().any(|s| s.busy.as_ref().is_some_and(|r| &r.tag == tag))
    }

    /// Drop queued (not yet started) requests that `keep` rejects.
    pub fn retain_queued(&mut self, keep: impl Fn(&T) -> bool) {
        self.queue.retain(|r| keep(&r.tag));
    }

    /// Bytes received so far and the total (-1 while unknown), for a running request.
    pub fn progress(&self, tag: &T) -> Option<(i64, i64)> {
        let s = self.slots.iter().find(|s| s.busy.as_ref().is_some_and(|r| &r.tag == tag))?;
        Some((s.node.get_downloaded_bytes() as i64, s.node.get_body_size() as i64))
    }

    /// Stop a request (queued or running). It is not reported.
    pub fn cancel(&mut self, tag: &T) {
        self.queue.retain(|r| &r.tag != tag);
        for s in self.slots.iter_mut() {
            if s.busy.as_ref().is_some_and(|r| &r.tag == tag) {
                s.node.cancel_request();
                s.busy = None;
            }
        }
    }

    /// Collect what finished since the last call, then start queued requests on free nodes.
    pub fn poll(&mut self) -> Vec<Response<T>> {
        let mut out = Vec::new();
        let finished: Vec<_> = self.finished.borrow_mut().drain(..).collect();
        for (k, result, code, body) in finished {
            // Cancelled meanwhile: nothing to report.
            let Some(req) = self.slots[k].busy.take() else { continue };
            let result = if result == 0 && (200..300).contains(&code) {
                Ok(body.to_vec())
            } else {
                Err(describe_failure(self.server, result, code))
            };
            if let (Err(e), Some(file)) = (&result, &req.to_file) {
                godot_warn!("[Http] {} -> {file}: {e}", req.url);
            }
            out.push(Response { tag: req.tag, result });
        }
        for k in 0..self.slots.len() {
            if self.slots[k].busy.is_some() {
                continue;
            }
            let Some(req) = self.queue.pop_front() else { break };
            let slot = &mut self.slots[k];
            slot.node.set_download_file(req.to_file.as_deref().unwrap_or(""));
            let headers = PackedStringArray::from(&[GString::from(format!("User-Agent: {USER_AGENT}").as_str())]);
            let err = slot.node.request_ex(&req.url).custom_headers(&headers).done();
            if err == GdError::OK {
                slot.busy = Some(req);
            } else {
                godot_warn!("[Http] can't request {}: {err:?}", req.url);
                out.push(Response { tag: req.tag, result: Err(format!("Can't start the request ({err:?}).")) });
            }
        }
        out
    }
}
