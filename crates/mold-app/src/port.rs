//! Where jobs run: a native thread, or a browser Web Worker. The UI keeps at
//! most one job in flight and only the newest waiting one.

use crate::job::{JobRequest, JobResult};

pub trait JobPort {
    fn send(&mut self, req: JobRequest);
    fn poll(&mut self) -> Option<JobResult>;
}

#[cfg(not(target_arch = "wasm32"))]
pub mod native {
    use std::sync::mpsc::{channel, Receiver, Sender};

    use super::*;
    use crate::job::Runner;
    use mold_manifold::ManifoldBackend;

    pub struct ThreadPort {
        tx: Sender<JobRequest>,
        rx: Receiver<JobResult>,
    }

    impl ThreadPort {
        pub fn new(ctx: eframe::egui::Context) -> ThreadPort {
            let (tx, job_rx) = channel::<JobRequest>();
            let (res_tx, rx) = channel();
            std::thread::Builder::new()
                .name("mold-jobs".into())
                .spawn(move || {
                    let mut runner = Runner::default();
                    while let Ok(req) = job_rx.recv() {
                        if res_tx.send(runner.run(&ManifoldBackend, req)).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                })
                .expect("spawn job thread");
            ThreadPort { tx, rx }
        }
    }

    impl JobPort for ThreadPort {
        fn send(&mut self, req: JobRequest) {
            let _ = self.tx.send(req);
        }
        fn poll(&mut self) -> Option<JobResult> {
            self.rx.try_recv().ok()
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub mod web {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;

    use super::*;
    use crate::job::{decode, encode};

    pub struct WorkerPort {
        worker: web_sys::Worker,
        inbox: Rc<RefCell<VecDeque<Vec<u8>>>>,
        _onmessage: Closure<dyn FnMut(web_sys::MessageEvent)>,
    }

    impl WorkerPort {
        pub fn new(ctx: eframe::egui::Context) -> Result<WorkerPort, JsValue> {
            let opts = web_sys::WorkerOptions::new();
            opts.set_type(web_sys::WorkerType::Module);
            let worker = web_sys::Worker::new_with_options("./worker.js", &opts)?;
            let inbox: Rc<RefCell<VecDeque<Vec<u8>>>> = Default::default();
            let inbox2 = inbox.clone();
            let onmessage = Closure::<dyn FnMut(_)>::new(move |e: web_sys::MessageEvent| {
                let bytes = js_sys::Uint8Array::new(&e.data()).to_vec();
                inbox2.borrow_mut().push_back(bytes);
                ctx.request_repaint();
            });
            worker.set_onmessage(Some(onmessage.as_ref().unchecked_ref()));
            Ok(WorkerPort { worker, inbox, _onmessage: onmessage })
        }
    }

    impl JobPort for WorkerPort {
        fn send(&mut self, req: JobRequest) {
            let bytes = encode(&req);
            let arr = js_sys::Uint8Array::from(&bytes[..]);
            let transfer = js_sys::Array::of1(&arr.buffer());
            if let Err(e) = self.worker.post_message_with_transfer(&arr, &transfer) {
                web_sys::console::error_1(&e);
            }
        }
        fn poll(&mut self) -> Option<JobResult> {
            let bytes = self.inbox.borrow_mut().pop_front()?;
            Some(decode(&bytes).unwrap_or_else(|e| JobResult { error: Some(e), ..Default::default() }))
        }
    }
}
