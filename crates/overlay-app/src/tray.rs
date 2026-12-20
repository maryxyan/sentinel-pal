#[cfg(windows)]
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    TrayIcon, TrayIconBuilder,
};

#[cfg(windows)]
pub fn start() -> anyhow::Result<TrayIcon> {
    let menu = Menu::new();
    menu.append(&MenuItem::with_id("watch", "Watch Now", true, None))?;
    menu.append(&MenuItem::with_id("privacy", "Pause Privacy", true, None))?;
    menu.append(&MenuItem::with_id("profile", "Switch API Profile", true, None))?;
    menu.append(&MenuItem::with_id("quit", "Quit", true, None))?;

    std::thread::spawn(|| {
        let receiver = MenuEvent::receiver();
        while let Ok(event) = receiver.recv() {
            if event.id.as_ref() == "quit" {
                // The desktop process owns shutdown; no direct exit hook is installed yet.
            }
        }
    });

    Ok(TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("SentinelPal")
        .build()?)
}

#[cfg(not(windows))]
pub fn start() -> anyhow::Result<()> {
    Ok(())
}
