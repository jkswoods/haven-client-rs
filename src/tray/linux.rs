//! Linux StatusNotifierItem and DBusMenu. The tray follows the session's
//! watcher across panel restarts without polling or blocking the UI thread.
use super::{eg, mpsc, Arc, Relaxed, State};
use futures_util::StreamExt;
use std::{collections::HashMap, sync::atomic::AtomicBool};
use tokio::sync::watch;
use zbus::{connection, interface, Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/Menu";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const DBUS_MENU: &str = "com.canonical.dbusmenu";
const SNI: &str = "org.kde.StatusNotifierItem";

pub(super) struct TrayIcon {
    updates: watch::Sender<(State, u64)>,
    ready: Arc<AtomicBool>,
}

type Pixmaps = Vec<(i32, i32, Vec<u8>)>;
type Properties = HashMap<&'static str, Variant<'static>>;
type Layout = (i32, Properties, Vec<Variant<'static>>);
type MenuEvent = (i32, String, OwnedVariant, u32);

#[derive(Clone)]
struct Desktop {
    ctx: eg::Context,
    events: mpsc::Sender<String>,
    state: watch::Receiver<(State, u64)>,
}

impl Desktop {
    fn send(&self, id: String) {
        if self.events.send(id).is_ok() {
            self.ctx.request_repaint_of(eg::ViewportId::ROOT);
        }
    }

    fn current(&self) -> (State, u64) {
        *self.state.borrow()
    }

    fn dispatch(&self, id: i32, event: &str) -> bool {
        let (state, generation) = self.current();
        let Some((name, _, enabled)) = state
            .rows()
            .into_iter()
            .enumerate()
            .find_map(|(index, row)| (menu_id(generation, index) == id).then_some(row))
        else {
            return false;
        };
        if event == "clicked" && enabled {
            self.send(format!("{generation}/{name}"));
        }
        true
    }
}

// Never reinterpret a click from a previous layout as a different action.
fn menu_id(generation: u64, index: usize) -> i32 {
    ((generation & 0x07ff_ffff) as i32) * 16 + index as i32 + 1
}

fn children(state: State, generation: u64) -> impl Iterator<Item = (i32, Properties)> {
    state
        .rows()
        .into_iter()
        .enumerate()
        .map(move |(n, (name, label, enabled))| {
            let props = if name.is_empty() {
                HashMap::from([("type", Variant::from("separator"))])
            } else {
                HashMap::from([
                    ("label", Variant::from(label)),
                    ("enabled", Variant::from(enabled)),
                ])
            };
            (menu_id(generation, n), props)
        })
}

#[interface(name = "com.canonical.dbusmenu")]
impl Desktop {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }
    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(out_args("revision", "layout"))]
    fn get_layout(&self, parent: i32, depth: i32, _properties: Vec<String>) -> (u32, Layout) {
        let (state, generation) = self.current();
        let mut rows = children(state, generation);
        let layout = if parent == 0 {
            let props = HashMap::from([("children-display", Variant::from("submenu"))]);
            let entries = if depth == 0 {
                Vec::new()
            } else {
                rows.map(|(id, props)| Variant::from((id, props, Vec::<Variant>::new())))
                    .collect()
            };
            (0, props, entries)
        } else {
            let props = rows
                .find(|(id, _)| *id == parent)
                .map(|(_, p)| p)
                .unwrap_or_default();
            (parent, props, Vec::new())
        };
        (generation as u32, layout)
    }
    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _properties: Vec<String>,
    ) -> Vec<(i32, Properties)> {
        let (state, generation) = self.current();
        children(state, generation)
            .filter(|(id, _)| ids.is_empty() || ids.contains(id))
            .collect()
    }
    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<Variant<'static>> {
        let (state, generation) = self.current();
        children(state, generation)
            .find(|(n, _)| *n == id)
            .and_then(|(_, mut p)| p.remove(name))
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("Unknown menu property".into()))
    }
    fn event(&self, id: i32, event: &str, _data: OwnedVariant, _timestamp: u32) {
        self.dispatch(id, event);
    }
    fn event_group(&self, events: Vec<MenuEvent>) -> Vec<i32> {
        events
            .into_iter()
            .filter_map(|(id, name, _, _)| (!self.dispatch(id, &name)).then_some(id))
            .collect()
    }
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }
    #[zbus(out_args("updates", "errors"))]
    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (vec![], vec![])
    }
}

struct Item {
    desktop: Desktop,
    pixmaps: Pixmaps,
    badge: Pixmaps,
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "Communications"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "haven-native"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn title(&self) -> String {
        self.desktop.current().0.label()
    }
    #[zbus(property)]
    fn window_id(&self) -> u32 {
        0
    }
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Pixmaps {
        if self.desktop.current().0.unread > 0 {
            self.badge.clone()
        } else {
            self.pixmaps.clone()
        }
    }
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pixmaps, String, String) {
        (String::new(), Vec::new(), self.title(), String::new())
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        MENU.try_into().unwrap()
    }
    fn activate(&self, _x: i32, _y: i32) {
        self.desktop.send("0/open".into());
    }
    fn secondary_activate(&self, x: i32, y: i32) {
        self.activate(x, y);
    }
    fn context_menu(&self, _x: i32, _y: i32) {}
    fn scroll(&self, _delta: i32, _orientation: &str) {}
}

async fn register(watcher: &Proxy<'_>, ready: &AtomicBool, ctx: &eg::Context) {
    let live = watcher
        .call::<_, _, ()>("RegisterStatusNotifierItem", &(ITEM,))
        .await
        .is_ok();
    ready.store(live, Relaxed);
    ctx.request_repaint_of(eg::ViewportId::ROOT);
}

async fn serve(item: Item, ready: &AtomicBool) -> zbus::Result<()> {
    let mut state = item.desktop.state.clone();
    let ctx = item.desktop.ctx.clone();
    let bus = connection::Builder::session()
        .serve_at(MENU, item.desktop.clone())
        .serve_at(ITEM, item)
        .build()
        .await?;
    // Keep the optional settings portal independent of tray registration.
    let _motion = tokio::spawn(crate::motion::watch_system(bus.clone(), ctx.clone()));
    let watcher = Proxy::new(&bus, WATCHER, "/StatusNotifierWatcher", WATCHER).await?;
    let mut owners = watcher.receive_owner_changed().await?;
    register(&watcher, ready, &ctx).await;
    loop {
        tokio::select! {
            changed=state.changed()=>{
                if changed.is_err(){break;}
                let revision=state.borrow_and_update().1 as u32;
                notify(&bus,revision).await?;
            }
            owner=owners.next()=>match owner {
                None=>break,
                Some(None)=>{ ready.store(false,Relaxed);ctx.request_repaint_of(eg::ViewportId::ROOT); }
                Some(Some(_))=>register(&watcher,ready,&ctx).await,
            }
        }
    }
    Ok(())
}

async fn notify(bus: &Connection, revision: u32) -> zbus::Result<()> {
    bus.emit_signal(
        None::<&str>,
        MENU,
        DBUS_MENU,
        "LayoutUpdated",
        &(revision, 0i32),
    )
    .await?;
    for signal in ["NewTitle", "NewToolTip", "NewIcon"] {
        bus.emit_signal(None::<&str>, ITEM, SNI, signal, &())
            .await?;
    }
    Ok(())
}

impl TrayIcon {
    pub fn new(
        ctx: eg::Context,
        events: mpsc::Sender<String>,
        pixels: image::RgbaImage,
    ) -> Option<Self> {
        let (updates, state) = watch::channel((State::default(), 0u64));
        let ready = Arc::<AtomicBool>::default();
        let live = ready.clone();
        let (width, height) = pixels.dimensions();
        let mut badge = super::marked(pixels.clone()).into_raw();
        for pixel in badge.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        let mut bytes = pixels.into_raw();
        // The StatusNotifierItem protocol carries pixels in network-order ARGB.
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        let item = Item {
            desktop: Desktop { ctx, events, state },
            pixmaps: vec![(width as i32, height as i32, bytes)],
            badge: vec![(width as i32, height as i32, badge)],
        };
        std::thread::Builder::new()
            .name("haven-tray".into())
            .spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    let _ = rt.block_on(serve(item, &live));
                }
                live.store(false, Relaxed);
            })
            .ok()?;
        Some(Self { updates, ready })
    }
    pub fn update(&self, state: State, generation: u64) {
        let _ = self.updates.send((state, generation));
    }
    pub fn available(&self) -> bool {
        self.ready.load(Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::Call;
    use std::time::{Duration, Instant};
    use tokio::sync::mpsc as signals;

    struct Panel(signals::UnboundedSender<(String, String)>);
    #[interface(name = "org.kde.StatusNotifierWatcher")]
    impl Panel {
        fn register_status_notifier_item(
            &self,
            path: &str,
            #[zbus(header)] header: zbus::message::Header<'_>,
        ) {
            let _ = self
                .0
                .send((header.sender().unwrap().to_string(), path.to_owned()));
        }
    }

    #[tokio::test]
    #[ignore = "runs inside dbus-run-session on Linux"]
    async fn linux_tray_round_trip() -> zbus::Result<()> {
        let (tx, mut registrations) = signals::unbounded_channel();
        let bus = connection::Builder::session()
            .name(WATCHER)
            .serve_at("/StatusNotifierWatcher", Panel(tx))
            .build()
            .await?;
        let (tx, events) = mpsc::channel();
        let icon =
            TrayIcon::new(eg::Context::default(), tx, crate::tray::artwork().unwrap()).unwrap();
        let (name, path) = tokio::time::timeout(Duration::from_secs(8), registrations.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(path, ITEM);
        let item = Proxy::new(&bus, name.as_str(), ITEM, SNI).await?;
        let pixels: Pixmaps = item.get_property("IconPixmap").await?;
        assert_eq!(pixels[0].2.len(), 32 * 32 * 4);
        item.call::<_, _, ()>("Activate", &(0i32, 0i32)).await?;
        assert_eq!(events.try_recv().unwrap(), "0/open");
        let state = State {
            call: Some(Call {
                started: Instant::now(),
                muted: false,
                deaf: false,
                private: false,
                sharing: true,
                camera: false,
            }),
            installing: false,
            unread: 0,
        };
        icon.update(state, 1);
        let menu = Proxy::new(&bus, name.as_str(), MENU, DBUS_MENU).await?;
        type Reply = (u32, (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>));
        let (revision, (_, _, items)): Reply = menu
            .call("GetLayout", &(0i32, -1i32, Vec::<String>::new()))
            .await?;
        assert_eq!(revision, 1);
        assert_eq!(items.len(), state.rows().len());
        let click = (menu_id(1, 2), "clicked", Variant::from(0i32), 0u32);
        menu.call::<_, _, ()>("Event", &click).await?;
        assert_eq!(events.try_recv().unwrap(), "1/mute");
        icon.update(State::default(), 2);
        menu.call::<_, _, ()>("Event", &click).await?;
        assert!(events.try_recv().is_err());
        Ok(())
    }
}
