//! Talking to the server, and the few things only the browser can do: downloads, new tabs,
//! choosing files and going to another address.
//!
//! Outside the browser (the picture program, `picture.rs`) the same requests go to a server on this
//! computer, one after the other, and the browser-only things do nothing.

pub enum Body {
    Empty,
    Json(String),
    #[cfg(target_arch = "wasm32")]
    File(web_sys::File),
}

/// What the connection that brings the server's news says.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub enum Signal {
    /// It is open (again).
    Open,
    /// It broke, or went silent; it is tried again by itself.
    Lost,
    /// One piece of news, as the server wrote it.
    News(String),
}

/// Whether the connection for the news is to be made anew: it isn't open 10 seconds after the last try (the browser
/// gave up on it, or asked over a connection that had died too), or it is, and nothing was heard for more than
/// twice as long as the server is ever silent.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn news_is_dead(open: bool, silent_ms: f64) -> bool {
    let most = if open { fileflop_shared::api::NEWS_EVERY as f64 * 2.0 + 5.0 } else { 10.0 };
    // (A clock that was set back counts as silence too.)
    silent_ms > most * 1000.0 || silent_ms < -most * 1000.0
}

const UNREACHABLE: &str = crate::lang::tl("The server can't be reached. Check the connection and try again.");

/// "/api/list?root=...&path=..." with every value encoded.
pub fn url(path: &str, params: &[(&str, &str)]) -> String {
    let mut out = path.to_string();
    for (i, (k, v)) in params.iter().enumerate() {
        out.push(if i == 0 { '?' } else { '&' });
        out.push_str(k);
        out.push('=');
        out.push_str(&encode(v));
    }
    out
}

/// A value made safe for an address: everything but letters, digits and `-_.!~*'()` becomes %XX
/// (the same as the browser's `encodeURIComponent`).
pub fn encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[usize::from(b >> 4)] as char);
            out.push(HEX[usize::from(b & 15)] as char);
        }
    }
    out
}

#[cfg(target_arch = "wasm32")]
pub use browser::*;
#[cfg(not(target_arch = "wasm32"))]
pub use local::*;

/// A picture the server is still busy making for others (503): asked again after a pause, a few times.
/// With what the answer says it is (its content type).
pub async fn fetch_picture(url: &str) -> Result<(u16, String, Vec<u8>), String> {
    let mut answer = fetch_typed("GET", url, Body::Empty).await;
    for wait in [1500, 3000, 6000, 10000] {
        if !matches!(answer, Ok((503, _, _))) {
            break;
        }
        pause(wait).await;
        answer = fetch_typed("GET", url, Body::Empty).await;
    }
    answer
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::{Body, UNREACHABLE};
    use fileflop_shared::api::CHANGE_HEADER;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;

    fn window() -> Option<web_sys::Window> {
        web_sys::window()
    }

    /// Lets something that waits for the server run beside the drawing.
    pub fn spawn(work: impl std::future::Future<Output = ()> + 'static) {
        wasm_bindgen_futures::spawn_local(work);
    }

    /// Waits this many milliseconds, letting the page go on.
    pub async fn pause(ms: i32) {
        let promise = js_sys::Promise::new(&mut |resolve, _| {
            if let Some(w) = window() {
                let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
            }
        });
        let _ = JsFuture::from(promise).await;
    }

    /// Sends a request to the server; the answer's status and body.
    pub async fn fetch(method: &str, url: &str, body: Body) -> Result<(u16, Vec<u8>), String> {
        fetch_typed(method, url, body).await.map(|(status, _, bytes)| (status, bytes))
    }

    /// The same, with what the answer says it is (its content type).
    pub async fn fetch_typed(method: &str, url: &str, body: Body) -> Result<(u16, String, Vec<u8>), String> {
        let fail = |_: JsValue| crate::lang::look(UNREACHABLE).to_string();
        let init = web_sys::RequestInit::new();
        init.set_method(method);
        init.set_credentials(web_sys::RequestCredentials::SameOrigin);
        let headers = web_sys::Headers::new().map_err(fail)?;
        if method != "GET" {
            headers.set(CHANGE_HEADER, &page_name()).map_err(fail)?;
        }
        match body {
            Body::Empty => {}
            Body::Json(text) => {
                headers.set("Content-Type", "application/json").map_err(fail)?;
                init.set_body(&JsValue::from_str(&text));
            }
            Body::File(file) => init.set_body(&file),
        }
        init.set_headers(&headers);
        let request = web_sys::Request::new_with_str_and_init(url, &init).map_err(fail)?;
        let w = window().ok_or(crate::lang::look(UNREACHABLE))?;
        let response: web_sys::Response = JsFuture::from(w.fetch_with_request(&request)).await.map_err(fail)?.dyn_into().map_err(fail)?;
        let status = response.status();
        let kind = response.headers().get("Content-Type").ok().flatten().unwrap_or_default();
        let buffer = JsFuture::from(response.array_buffer().map_err(fail)?).await.map_err(fail)?;
        Ok((status, kind, js_sys::Uint8Array::new(&buffer).to_vec()))
    }

    /// A picture's pixels (width, height, RGBA, not premultiplied), read by the browser's own decoder
    /// (`fileflopDecode` in static/start.js: `createImageBitmap`, which decodes away from the page's thread).
    /// None when the browser can't.
    pub async fn browser_decode(bytes: &[u8], kind: &str) -> Option<(usize, usize, Vec<u8>)> {
        let w = window()?;
        let decode: js_sys::Function = js_sys::Reflect::get(&w, &JsValue::from_str("fileflopDecode")).ok()?.dyn_into().ok()?;
        let promise: js_sys::Promise = decode.call2(&w, &js_sys::Uint8Array::from(bytes), &JsValue::from_str(kind)).ok()?.dyn_into().ok()?;
        let got: js_sys::Array = JsFuture::from(promise).await.ok()?.dyn_into().ok()?;
        let (width, height) = (got.get(0).as_f64()? as usize, got.get(1).as_f64()? as usize);
        let pixels: js_sys::Uint8Array = got.get(2).dyn_into().ok()?;
        (pixels.length() as usize == width * height * 4).then(|| (width, height, pixels.to_vec()))
    }

    thread_local! {
        static PAGE: String = {
            let n = (js_sys::Math::random() * 1e15) as u64;
            format!("p{n:x}{:x}", (js_sys::Math::random() * 1e15) as u64)
        };
        static NEWS: std::cell::RefCell<Option<web_sys::EventSource>> = const { std::cell::RefCell::new(None) };
        /// What gets the news while the page listens, and when something was last heard (or it was last tried).
        static TELL: std::cell::RefCell<Option<Tell>> = const { std::cell::RefCell::new(None) };
        static HEARD: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
        static WATCHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    type Tell = std::rc::Rc<dyn Fn(super::Signal)>;

    /// This open page's own name (made up when it starts), sent with every change so the server
    /// doesn't tell the page about what it did itself.
    pub fn page_name() -> String {
        PAGE.with(|p| p.clone())
    }

    /// Opens the connection on which the server tells this page what changed. `on` gets what arrives, until
    /// `stop_listening`.
    pub fn listen(on: impl Fn(super::Signal) + 'static) {
        TELL.with(|t| *t.borrow_mut() = Some(std::rc::Rc::new(on)));
        connect();
        watch();
    }

    /// Looks every few seconds, and when the page is looked at again, whether the connection still lives. The
    /// browser gives up for good when a tunnel or proxy answers with an error once, and doesn't notice a connection
    /// that died while the computer slept. (Beside the drawing, which stands still in a hidden tab.)
    fn watch() {
        if WATCHED.with(|w| w.replace(true)) {
            return;
        }
        let Some(w) = window() else { return };
        let look = Closure::<dyn FnMut()>::new(|| {
            let Some(on) = TELL.with(|t| t.borrow().clone()) else { return };
            let open = NEWS.with(|n| n.borrow().as_ref().is_some_and(|s| s.ready_state() == web_sys::EventSource::OPEN));
            if super::news_is_dead(open, js_sys::Date::now() - HEARD.with(|h| h.get())) {
                on(super::Signal::Lost);
                connect();
            }
        });
        let f: &js_sys::Function = look.as_ref().unchecked_ref();
        let _ = w.set_interval_with_callback_and_timeout_and_arguments_0(f, 5000);
        for event in ["focus", "online", "pageshow"] {
            let _ = w.add_event_listener_with_callback(event, f);
        }
        if let Some(doc) = w.document() {
            let _ = doc.add_event_listener_with_callback("visibilitychange", f);
        }
        look.forget();
    }

    fn connect() {
        close();
        let Some(on) = TELL.with(|t| t.borrow().clone()) else { return };
        HEARD.with(|h| h.set(js_sys::Date::now()));
        let Ok(source) = web_sys::EventSource::new(&super::url("/api/events", &[("me", &page_name())])) else { return };
        let (a, b, c) = (on.clone(), on.clone(), on);
        let message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
            HEARD.with(|h| h.set(js_sys::Date::now()));
            if let Some(text) = e.data().as_string() {
                a(super::Signal::News(text));
            }
        });
        let open = Closure::<dyn FnMut()>::new(move || {
            HEARD.with(|h| h.set(js_sys::Date::now()));
            b(super::Signal::Open);
        });
        let error = Closure::<dyn FnMut()>::new(move || c(super::Signal::Lost));
        source.set_onmessage(Some(message.as_ref().unchecked_ref()));
        source.set_onopen(Some(open.as_ref().unchecked_ref()));
        source.set_onerror(Some(error.as_ref().unchecked_ref()));
        // (The closures live as long as the page: three small ones per connection.)
        message.forget();
        open.forget();
        error.forget();
        NEWS.with(|n| *n.borrow_mut() = Some(source));
    }

    pub fn stop_listening() {
        TELL.with(|t| t.borrow_mut().take());
        close();
    }

    fn close() {
        NEWS.with(|n| {
            if let Some(source) = n.borrow_mut().take() {
                source.set_onmessage(None);
                source.set_onopen(None);
                source.set_onerror(None);
                source.close();
            }
        });
    }

    /// Where files dragged in from the computer are held right now, in the browser's own measure
    /// (`start.js` notes it down).
    pub fn file_drag_at() -> Option<(f32, f32)> {
        let at = js_sys::Reflect::get(&window()?.into(), &JsValue::from_str("fileflopDragAt")).ok()?;
        let at: js_sys::Array = at.dyn_into().ok()?;
        Some((at.get(0).as_f64()? as f32, at.get(1).as_f64()? as f32))
    }

    /// The file this page has open now (an `OpenSaid` as JSON), which `start.js` tells the server and repeats.
    pub fn holds_open(said: &str) {
        let Some(w) = window() else { return };
        if let Some(f) = js_sys::Reflect::get(&w, &JsValue::from_str("fileflopHoldsOpen")).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) {
            let _ = f.call3(&w, &JsValue::from_str(said), &JsValue::from_str(CHANGE_HEADER), &JsValue::from_str(&page_name()));
        }
    }

    /// Says whether Ctrl+F is the page's own just now (a pad, the text editor or a text file looked
    /// at): `start.js` then keeps the browser's own find from opening as well.
    pub fn own_find(on: bool) {
        if let Some(w) = window() {
            let _ = js_sys::Reflect::set(&w.into(), &JsValue::from_str("fileflopOwnFind"), &JsValue::from_bool(on));
        }
    }

    /// Names the tab icon as chosen in the page's icon links (`/favicon.svg?v=orange`), so the browser fetches a
    /// new choice at once instead of keeping the one it has (plan 050). The logo is a PNG at both addresses.
    pub fn tab_icon(mark: &str, png: bool) {
        let Some(doc) = window().and_then(|w| w.document()) else { return };
        for (selector, address) in [("link[rel='icon']", "/favicon.svg"), ("link[rel='alternate icon']", "/favicon.ico")] {
            let Ok(Some(link)) = doc.query_selector(selector) else { continue };
            let href = format!("{address}?v={mark}");
            if link.get_attribute("href").as_deref() != Some(href.as_str()) {
                let _ = link.set_attribute("href", &href);
                if address == "/favicon.svg" {
                    let _ = link.set_attribute("type", if png { "image/png" } else { "image/svg+xml" });
                }
            }
        }
    }

    /// Lets the browser save what the address hands out.
    pub fn download(address: &str) {
        let Some(doc) = window().and_then(|w| w.document()) else { return };
        let Ok(a) = doc.create_element("a") else { return };
        let Ok(a) = a.dyn_into::<web_sys::HtmlAnchorElement>() else { return };
        if address.starts_with("/api/file?") || address.starts_with("/api/ticket/") {
            let join = if address.contains('?') { '&' } else { '?' };
            a.set_href(&format!("{address}{join}resume={}", js_sys::Date::now()));
        } else {
            a.set_href(address);
        }
        a.set_download("");
        a.click();
    }

    /// Lets the browser save a text the page has (a pad) as a file of this name; nothing goes to the server.
    pub fn download_text(name: &str, text: &str) {
        let Some(doc) = window().and_then(|w| w.document()) else { return };
        let parts = js_sys::Array::of1(&JsValue::from_str(text));
        let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) else { return };
        let Ok(address) = web_sys::Url::create_object_url_with_blob(&blob) else { return };
        if let Ok(a) = doc.create_element("a").and_then(|a| a.dyn_into::<web_sys::HtmlAnchorElement>().map_err(Into::into)) {
            a.set_href(&address);
            a.set_download(name);
            a.click();
        }
        // (The address is left alone: taking it back at once stops the download in some browsers.)
    }

    /// What follows `#` in the page's address (a link from a mail), or empty.
    pub fn fragment() -> String {
        window().and_then(|w| w.location().hash().ok()).unwrap_or_default()
    }

    /// Opens an address in a new tab of the browser.
    pub fn open_tab(address: &str) {
        if let Some(w) = window() {
            let _ = w.open_with_url_and_target_and_features(address, "_blank", "noopener");
        }
    }

    /// The clipboard is promised now, during a click, for a text that comes later (`copy_now`): `fileflopCopySoon`
    /// in static/start.js. False when the browser can't: then the text is copied the usual way when it comes.
    pub fn copy_soon() -> bool {
        let Some(w) = window() else { return false };
        let found = js_sys::Reflect::get(&w, &JsValue::from_str("fileflopCopySoon")).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
        found.and_then(|f| f.call0(&JsValue::NULL).ok()).and_then(|v| v.as_bool()).unwrap_or(false)
    }

    /// The text promised by `copy_soon` (None: nothing is copied after all).
    pub fn copy_now(text: Option<&str>) {
        call_page("fileflopCopyNow", &text.map(JsValue::from_str).unwrap_or(JsValue::NULL));
    }

    /// Calls a function of static/start.js by its name, when it is there.
    fn call_page(name: &str, with: &JsValue) {
        let Some(w) = window() else { return };
        let found = js_sys::Reflect::get(&w, &JsValue::from_str(name)).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
        if let Some(f) = found {
            let _ = f.call1(&JsValue::NULL, with);
        }
    }

    /// Has the browser fetch these editors (their folders) into its cache in the background, once per page.
    pub fn fetch_editors(folders: &[String]) {
        let list: js_sys::Array = folders.iter().map(|f| JsValue::from_str(f)).collect();
        call_page("fileflopFetchEditors", &list);
    }

    /// An editor is being opened: its download goes before those in the background.
    pub fn editor_opened(folder: &str) {
        call_page("fileflopEditorOpened", &JsValue::from_str(folder));
    }

    /// Leaves the page for another address (the sign-in provider).
    pub fn go_to(address: &str) {
        if let Some(w) = window() {
            let _ = w.location().set_href(address);
        }
    }

    /// Asks the person to choose files; `chosen` gets them (never called when they cancel).
    pub fn pick_files(chosen: impl FnOnce(Vec<web_sys::File>) + 'static) {
        let Some(doc) = window().and_then(|w| w.document()) else { return };
        let Ok(input) = doc.create_element("input") else { return };
        let Ok(input) = input.dyn_into::<web_sys::HtmlInputElement>() else { return };
        input.set_type("file");
        input.set_multiple(true);
        let held = input.clone();
        let mut chosen = Some(chosen);
        let on_change = Closure::<dyn FnMut()>::new(move || {
            let mut files = Vec::new();
            if let Some(list) = held.files() {
                for i in 0..list.length() {
                    if let Some(f) = list.get(i) {
                        files.push(f);
                    }
                }
            }
            if let Some(done) = chosen.take() {
                if !files.is_empty() {
                    done(files);
                }
            }
        });
        input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
        // (The closure lives as long as the page: one small one per time files are chosen.)
        on_change.forget();
        input.click();
    }

    /// Asks the person to choose a folder; `chosen` gets its files, each with its path inside the folder's
    /// parent ("Trip/Day 1/a.jpg"), as the browser gives it. (Never called when they cancel, or for an empty folder.)
    pub fn pick_folder(chosen: impl FnOnce(Vec<(String, Body)>) + 'static) {
        let Some(doc) = window().and_then(|w| w.document()) else { return };
        let Ok(input) = doc.create_element("input") else { return };
        let Ok(input) = input.dyn_into::<web_sys::HtmlInputElement>() else { return };
        input.set_type("file");
        let _ = input.set_attribute("webkitdirectory", "");
        let held = input.clone();
        let mut chosen = Some(chosen);
        let on_change = Closure::<dyn FnMut()>::new(move || {
            let mut files = Vec::new();
            if let Some(list) = held.files() {
                for i in 0..list.length() {
                    if let Some(f) = list.get(i) {
                        let path = js_sys::Reflect::get(&f, &JsValue::from_str("webkitRelativePath")).ok().and_then(|v| v.as_string()).filter(|p| !p.is_empty()).unwrap_or_else(|| f.name());
                        files.push((path, Body::File(f)));
                    }
                }
            }
            if let Some(done) = chosen.take() {
                if !files.is_empty() {
                    done(files);
                }
            }
        });
        input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
        on_change.forget();
        input.click();
    }

    /// Sets what happens when a folder is dropped onto the page from the computer. The page's start script
    /// reads the folder (static/start.js) and calls this as it goes, for each drop (its number, the name of the
    /// folder dropped): at once with nothing, then with the files found since, each with its path
    /// ("Trip/Day 1/a.jpg"), and last (`last`) with how many things couldn't be read. A drop of files only never
    /// comes here.
    pub fn on_folder_drop(dropped: impl Fn(u64, String, Vec<(String, Body)>, usize, bool) + 'static) {
        let Some(window) = window() else { return };
        let heard = Closure::<dyn Fn(f64, String, js_sys::Array, js_sys::Array, f64, bool)>::new(move |drop: f64, top: String, paths: js_sys::Array, files: js_sys::Array, unread: f64, last: bool| {
            let mut all = Vec::new();
            for i in 0..paths.length().min(files.length()) {
                if let (Some(path), Ok(file)) = (paths.get(i).as_string(), files.get(i).dyn_into::<web_sys::File>()) {
                    all.push((path, Body::File(file)));
                }
            }
            dropped(drop as u64, top, all, unread as usize, last);
        });
        let _ = js_sys::Reflect::set(&window, &JsValue::from_str("fileflopFolderDropped"), heard.as_ref());
        // (It lives as long as the page.)
        heard.forget();
    }

    /// Sets what happens when files are pasted (a picture copied) while the page takes them (`takes_paste`):
    /// `pasted` gets each one with its name and kind ("image/png"). start.js listens, and lets a paste
    /// that holds text go on as usual.
    pub fn on_paste(pasted: impl Fn(Vec<(String, String, Body)>) + 'static) {
        let Some(window) = window() else { return };
        let heard = Closure::<dyn Fn(js_sys::Array)>::new(move |files: js_sys::Array| {
            let mut all = Vec::new();
            for f in files.iter() {
                if let Ok(file) = f.dyn_into::<web_sys::File>() {
                    all.push((file.name(), file.type_(), Body::File(file)));
                }
            }
            pasted(all);
        });
        let _ = js_sys::Reflect::set(&window, &JsValue::from_str("fileflopFilesPasted"), heard.as_ref());
        // (It lives as long as the page.)
        heard.forget();
    }

    /// Says whether a paste of files is the page's just now (an open pad): start.js then hands them over.
    pub fn takes_paste(on: bool) {
        if let Some(w) = window() {
            let _ = js_sys::Reflect::set(&w.into(), &JsValue::from_str("fileflopTakesPaste"), &JsValue::from_bool(on));
        }
    }

    /// A request on its way that tells how far it is (an upload). `stop` ends it; nothing is called after.
    pub struct Sending {
        request: JsValue,
        // (Kept while the request is on its way; dropped with it.)
        _progress: Closure<dyn FnMut(f64)>,
        _done: Closure<dyn FnMut(f64, JsValue)>,
    }

    impl Sending {
        pub fn stop(&self) {
            if let Ok(stop) = js_sys::Reflect::get(&self.request, &JsValue::from_str("stop")).and_then(|f| f.dyn_into::<js_sys::Function>()) {
                let _ = stop.call0(&self.request);
            }
        }
    }

    /// Sends a POST with an XMLHttpRequest (`fileflopSend` in static/start.js), which, unlike `fetch`, tells
    /// how much of what is sent has gone: `progress` gets the bytes so far, `done` the status and answer as
    /// `fetch` would. The page's header and its cookies go with it, as with every change.
    pub fn send_with_progress(url: &str, body: Body, progress: impl FnMut(f64) + 'static, done: impl FnOnce(Result<(u16, Vec<u8>), String>) + 'static) -> Result<Sending, String> {
        let w = window().ok_or(crate::lang::look(UNREACHABLE))?;
        let send: js_sys::Function = js_sys::Reflect::get(&w, &JsValue::from_str("fileflopSend")).ok().and_then(|f| f.dyn_into().ok()).ok_or(crate::lang::look(UNREACHABLE))?;
        let body: JsValue = match body {
            Body::Empty => JsValue::NULL,
            Body::Json(text) => JsValue::from_str(&text),
            Body::File(file) => file.into(),
        };
        let mut done = Some(done);
        // (Status 0: the server couldn't be reached.)
        let done = Closure::<dyn FnMut(f64, JsValue)>::new(move |status: f64, text: JsValue| {
            if let Some(d) = done.take() {
                d(if status < 1.0 { Err(crate::lang::look(UNREACHABLE).to_string()) } else { Ok((status as u16, text.as_string().unwrap_or_default().into_bytes())) });
            }
        });
        let progress = Closure::<dyn FnMut(f64)>::new(progress);
        let args = js_sys::Array::of5(&JsValue::from_str(url), &JsValue::from_str(CHANGE_HEADER), &JsValue::from_str(&page_name()), &body, progress.as_ref());
        args.push(done.as_ref());
        let request = send.apply(&w, &args).map_err(|_| crate::lang::look(UNREACHABLE).to_string())?;
        Ok(Sending { request, _progress: progress, _done: done })
    }

    /// While something is being uploaded, leaving or reloading the page asks first (start.js listens).
    pub fn leaving_asks(on: bool) {
        if let Some(w) = window() {
            let _ = js_sys::Reflect::set(&w.into(), &JsValue::from_str("fileflopUploading"), &JsValue::from_bool(on));
        }
    }

    /// What a file chosen on the computer holds.
    pub async fn read_file(file: &web_sys::File) -> Result<Vec<u8>, String> {
        let buffer = JsFuture::from(file.array_buffer()).await.map_err(|_| crate::lang::t("That file can't be read.").to_string())?;
        Ok(js_sys::Uint8Array::new(&buffer).to_vec())
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod local {
    use super::{Body, UNREACHABLE};
    use fileflop_shared::api::CHANGE_HEADER;
    use std::cell::RefCell;
    use std::future::Future;
    use std::io::Read;
    use std::pin::Pin;
    use std::sync::Mutex;
    use std::task::{Context, Waker};
    use std::time::Duration;

    /// The longest one request may take, and the most that is read of an answer.
    const TIME_LIMIT: Duration = Duration::from_secs(30);
    const MOST_BYTES: u64 = 64 * 1024 * 1024;

    /// The server being asked ("http://127.0.0.1:<port>") and the session it gave.
    static SERVER: Mutex<(String, Option<String>)> = Mutex::new((String::new(), None));

    /// Every request sent and the bytes of its answer, for measuring what the page asks (`measure.rs`).
    static ASKED: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());

    static COUNTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// What was asked since the last time, each address with the bytes of its answer; forgets them, and
    /// keeps counting from now on (nothing is kept before the first call).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn asked() -> Vec<(String, usize)> {
        COUNTING.store(true, std::sync::atomic::Ordering::Relaxed);
        std::mem::take(&mut *ASKED.lock().unwrap_or_else(|e| e.into_inner()))
    }

    type Work = Pin<Box<dyn Future<Output = ()>>>;
    thread_local! {
        /// What was started and hasn't run yet. It runs between two frames (`run_waiting`), never in
        /// the middle of what started it.
        static WAITING: RefCell<Vec<Work>> = const { RefCell::new(Vec::new()) };
    }

    /// Says which server to ask. Only an address on this computer is taken.
    pub fn connect(address: &str) -> Result<(), String> {
        let address = address.trim_end_matches('/');
        if !address.starts_with("http://127.0.0.1:") {
            return Err("Pictures are only taken of a server on this computer.".into());
        }
        *SERVER.lock().unwrap_or_else(|e| e.into_inner()) = (address.to_string(), None);
        Ok(())
    }

    pub fn spawn(work: impl Future<Output = ()> + 'static) {
        WAITING.with(|w| w.borrow_mut().push(Box::pin(work)));
    }

    /// How much is still to be asked.
    pub fn waiting() -> usize {
        WAITING.with(|w| w.borrow().len())
    }

    /// Runs what was started since the last time, to its end.
    pub fn run_waiting() {
        let work: Vec<Work> = WAITING.with(|w| w.borrow_mut().drain(..).collect());
        let mut context = Context::from_waker(Waker::noop());
        for mut one in work {
            // (A request here answers before it returns, so nothing ever has to wait; the count is a guard.)
            for _ in 0..1000 {
                if one.as_mut().poll(&mut context).is_ready() {
                    break;
                }
            }
        }
    }

    pub async fn fetch(method: &str, url: &str, body: Body) -> Result<(u16, Vec<u8>), String> {
        fetch_now(method, url, body)
    }

    pub async fn pause(ms: i32) {
        std::thread::sleep(std::time::Duration::from_millis(ms.max(0) as u64));
    }

    pub async fn fetch_typed(method: &str, url: &str, body: Body) -> Result<(u16, String, Vec<u8>), String> {
        fetch_with_type(method, url, body)
    }

    /// Sends a file that isn't text (a made-up one, for a picture) and waits for the answer's status.
    #[cfg_attr(not(feature = "picture"), allow(dead_code))]
    pub fn send_bytes_now(url: &str, bytes: &[u8]) -> Result<u16, String> {
        let (server, session) = SERVER.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut request = ureq::AgentBuilder::new().timeout(TIME_LIMIT).redirects(0).build().post(&format!("{server}{url}")).set(CHANGE_HEADER, &page_name());
        if let Some(session) = &session {
            request = request.set("Cookie", session);
        }
        match request.send_bytes(bytes) {
            Ok(a) => Ok(a.status()),
            Err(ureq::Error::Status(status, _)) => Ok(status),
            Err(_) => Err(crate::lang::look(UNREACHABLE).into()),
        }
    }

    /// Sends a request and waits for the answer: its status and body.
    pub fn fetch_now(method: &str, url: &str, body: Body) -> Result<(u16, Vec<u8>), String> {
        fetch_with_type(method, url, body).map(|(status, _, bytes)| (status, bytes))
    }

    fn fetch_with_type(method: &str, url: &str, body: Body) -> Result<(u16, String, Vec<u8>), String> {
        let (server, session) = SERVER.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if server.is_empty() {
            return Err(crate::lang::look(UNREACHABLE).into());
        }
        let agent = ureq::AgentBuilder::new().timeout(TIME_LIMIT).redirects(0).build();
        let mut request = agent.request(method, &format!("{server}{url}"));
        if method != "GET" {
            request = request.set(CHANGE_HEADER, &page_name());
        }
        if let Some(session) = &session {
            request = request.set("Cookie", session);
        }
        let answer = match body {
            Body::Empty => request.call(),
            Body::Json(text) => request.set("Content-Type", "application/json").send_string(&text),
        };
        let answer = match answer {
            Ok(a) => a,
            Err(ureq::Error::Status(_, a)) => a,
            Err(_) => return Err(crate::lang::look(UNREACHABLE).into()),
        };
        // The session the server hands out is kept, as a browser keeps its cookie.
        if let Some(cookie) = answer.header("Set-Cookie").and_then(|c| c.split(';').next()) {
            if cookie.contains('=') {
                SERVER.lock().unwrap_or_else(|e| e.into_inner()).1 = Some(cookie.trim().to_string());
            }
        }
        let status = answer.status();
        let kind = answer.header("Content-Type").unwrap_or_default().to_string();
        let mut bytes = Vec::new();
        answer.into_reader().take(MOST_BYTES).read_to_end(&mut bytes).map_err(|_| crate::lang::look(UNREACHABLE).to_string())?;
        if COUNTING.load(std::sync::atomic::Ordering::Relaxed) {
            ASKED.lock().unwrap_or_else(|e| e.into_inner()).push((format!("{method} {url}"), bytes.len()));
        }
        Ok((status, kind, bytes))
    }

    pub fn page_name() -> String {
        "picture".into()
    }

    /// (Uploads come only from the browser; here the request is sent at once, without news of progress.)
    pub struct Sending;

    impl Sending {
        pub fn stop(&self) {}
    }

    pub fn send_with_progress(url: &str, body: Body, _progress: impl FnMut(f64) + 'static, done: impl FnOnce(Result<(u16, Vec<u8>), String>) + 'static) -> Result<Sending, String> {
        done(fetch_now("POST", url, body));
        Ok(Sending)
    }

    // What only a browser can do does nothing here.
    pub fn leaving_asks(_on: bool) {}
    pub fn listen(_on: impl Fn(super::Signal) + 'static) {}
    pub fn file_drag_at() -> Option<(f32, f32)> {
        None
    }
    pub fn stop_listening() {}
    pub fn own_find(_on: bool) {}
    pub fn holds_open(_said: &str) {}
    pub fn takes_paste(_on: bool) {}
    pub fn download(_address: &str) {}
    pub fn tab_icon(_mark: &str, _png: bool) {}
    pub fn download_text(_name: &str, _text: &str) {}
    pub fn open_tab(_address: &str) {}
    pub fn copy_soon() -> bool {
        false
    }
    pub fn copy_now(_text: Option<&str>) {}
    pub fn fetch_editors(_folders: &[String]) {}
    pub fn editor_opened(_folder: &str) {}
    pub fn go_to(_address: &str) {}
    pub fn fragment() -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::news_is_dead;
    use super::{encode, url};

    #[test]
    fn a_silent_connection_is_made_anew() {
        assert!(!news_is_dead(true, 25_000.0), "one sign of life late");
        assert!(news_is_dead(true, 46_000.0));
        assert!(!news_is_dead(false, 5_000.0), "not again at once");
        assert!(news_is_dead(false, 11_000.0));
        assert!(news_is_dead(true, -3_600_000.0), "the clock was set back");
    }

    #[test]
    fn values_in_addresses_are_encoded() {
        assert_eq!(encode("plain-Name_1.txt"), "plain-Name_1.txt");
        assert_eq!(encode("a b&c=d#e?f/g%h+i"), "a%20b%26c%3Dd%23e%3Ff%2Fg%25h%2Bi");
        assert_eq!(encode("Füße 日本.txt"), "F%C3%BC%C3%9Fe%20%E6%97%A5%E6%9C%AC.txt");
        assert_eq!(encode("it's (1)!~*"), "it's%20(1)!~*");
        assert_eq!(url("/api/state", &[]), "/api/state");
        assert_eq!(url("/api/list", &[("root", "home"), ("path", "Photos/2024 & more")]), "/api/list?root=home&path=Photos%2F2024%20%26%20more");
    }
}
