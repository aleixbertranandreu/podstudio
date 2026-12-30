//! Native D-Bus (`zbus`) MPRIS2 media orchestration & desktop notifications.
//! Zero subprocess spawning for auto-pause/resume on ear removal or mic tests.

use futures_util::StreamExt;
use zbus::message::Type as MessageType;
use zbus::{Connection, MatchRule, MessageStream, Proxy};

/// Return D-Bus bus names of all MPRIS2 players currently in `"Playing"` state.
pub async fn get_playing_players() -> Vec<String> {
    let Ok(conn) = Connection::session().await else {
        return Vec::new();
    };
    let Ok(dbus_proxy) = Proxy::new(
        &conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await
    else {
        return Vec::new();
    };

    let Ok(names) = dbus_proxy.call::<_, _, Vec<String>>("ListNames", &()).await else {
        return Vec::new();
    };

    let mut playing = Vec::new();
    for name in names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
    {
        if let Ok(p) = Proxy::new(
            &conn,
            name.as_str(),
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        )
        .await
        {
            if let Ok(status) = p.get_property::<String>("PlaybackStatus").await {
                if status == "Playing" {
                    playing.push(name);
                }
            }
        }
    }
    playing
}

/// Calls `changed` whenever a player starts, stops, or goes away.
pub async fn watch_players(changed: impl Fn()) -> zbus::Result<()> {
    let conn = Connection::session().await?;
    let signals = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .interface("org.freedesktop.DBus.Properties")?
        .member("PropertiesChanged")?
        .path("/org/mpris/MediaPlayer2")?
        .build();
    let mut signals = MessageStream::for_match_rule(signals, &conn, None).await?;
    let names = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg0ns("org.mpris.MediaPlayer2")?
        .build();
    let mut names = MessageStream::for_match_rule(names, &conn, None).await?;
    loop {
        tokio::select! {
            msg = signals.next() => if msg.is_none() { return Ok(()) },
            msg = names.next() => if msg.is_none() { return Ok(()) },
        }
        changed();
    }
}

pub async fn pause_players(players: &[String]) {
    let Ok(conn) = Connection::session().await else {
        return;
    };
    for name in players {
        if let Ok(p) = Proxy::new(
            &conn,
            name.as_str(),
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        )
        .await
        {
            let _ = p.call::<_, _, ()>("Pause", &()).await;
        }
    }
}

pub async fn resume_players(players: &[String]) {
    let Ok(conn) = Connection::session().await else {
        return;
    };
    for name in players {
        if let Ok(p) = Proxy::new(
            &conn,
            name.as_str(),
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        )
        .await
        {
            let _ = p.call::<_, _, ()>("Play", &()).await;
        }
    }
}

/// Send a native Freedesktop desktop notification over Session D-Bus.
pub async fn notify(summary: &str, body: &str) {
    let Ok(conn) = Connection::session().await else {
        return;
    };
    let Ok(proxy) = Proxy::new(
        &conn,
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .await
    else {
        return;
    };
    let actions: Vec<&str> = Vec::new();
    let hints: std::collections::HashMap<&str, zbus::zvariant::Value<'_>> =
        std::collections::HashMap::new();
    let _ = proxy
        .call::<_, _, u32>(
            "Notify",
            &("PodStudio", 0u32, "audio-headphones", summary, body, actions, hints, 3500i32),
        )
        .await;
}
