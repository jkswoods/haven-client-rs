//! The desktop owns its notification IDs. Correlate clicks only with the
//! current ID from the org.freedesktop.Notifications owner.
use super::{feedback, Banner, CLICK, DISPLAY_ONLY, READY, UNAVAILABLE};
use futures_util::StreamExt;
use std::collections::HashMap;
use tokio::sync::watch;
use zbus::{Connection, Proxy, Variant};

const SERVICE: &str = "org.freedesktop.Notifications";
pub(super) struct Driver(watch::Sender<Option<Banner>>);
impl Driver {
    pub(super) fn start() -> Self {
        let (tx, rx) = watch::channel(None);
        let started = std::thread::Builder::new()
            .name("haven-desktop-alerts".into())
            .spawn(move || {
                if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    if runtime.block_on(serve(rx)).is_ok() {
                        return;
                    }
                }
                feedback(UNAVAILABLE, 0);
            });
        if started.is_err() {
            feedback(UNAVAILABLE, 0);
        }
        Self(tx)
    }
    pub(super) fn change(&mut self, banner: Option<Banner>) {
        let _ = self.0.send(banner);
    }
}

async fn close(service: &Proxy<'_>, current: &mut Option<(u32, u64)>) {
    if let Some((id, _)) = current.take() {
        let _ = service.call::<_, _, ()>("CloseNotification", &(id,)).await;
    }
}

async fn serve(mut rx: watch::Receiver<Option<Banner>>) -> zbus::Result<()> {
    let bus = Connection::session().await?;
    let service = Proxy::new(&bus, SERVICE, "/org/freedesktop/Notifications", SERVICE).await?;
    let mut opened = service.receive_signal("ActionInvoked").await?;
    let mut closed = service.receive_signal("NotificationClosed").await?;
    let mut owner = service.receive_owner_changed().await?;
    let caps: Vec<String> = service.call("GetCapabilities", &()).await?;
    let actions = if caps.iter().any(|c| c == "actions") {
        vec!["default", "Open Haven Native"]
    } else {
        vec![]
    };
    feedback(
        if actions.is_empty() {
            DISPLAY_ONLY
        } else {
            READY
        },
        0,
    );
    let mut current: Option<(u32, u64)> = None;
    loop {
        tokio::select! {
            changed=rx.changed()=>{
                if changed.is_err(){close(&service,&mut current).await;return Ok(());}
                let latest=*rx.borrow_and_update();
                let Some(banner)=latest else { close(&service,&mut current).await;continue; };
                let hints=HashMap::from([
                    ("suppress-sound",Variant::from(true)),("transient",Variant::from(true)),
                    ("desktop-entry",Variant::from("haven-native")),
                ]);
                let replace=current.map_or(0,|(id,_)|id);
                let id:u32=service.call("Notify",&("Haven Native",replace,"haven-native","Haven Native",banner.text,&actions,hints,120000i32)).await?;
                current=Some((id,banner.token));
            }
            Some(msg)=opened.next()=>{
                if let Ok((id,key))=msg.body().deserialize::<(u32,String)>() {
                    if let Some((_,token))=current.filter(|(n,_)|*n==id && key=="default"){
                        feedback(CLICK,token);
                    }
                }
            }
            Some(msg)=closed.next()=>{
                if let Ok((id,_))=msg.body().deserialize::<(u32,u32)>() {
                    if current.is_some_and(|(n,_)|n==id) {current=None;}
                }
            }
            change=owner.next()=>{
                current=None;
                if change.is_none(){feedback(UNAVAILABLE,0);return Ok(());}
            }
        }
    }
}
