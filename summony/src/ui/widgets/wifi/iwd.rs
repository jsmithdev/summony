use std::collections::HashMap;

use zbus::wire::{OwnedObjectPath, OwnedVariant};

use super::state::{NetworkInfo, WifiState};

const SERVICE: &str = "net.connman.iwd";
const DEVICE: &str = "net.connman.iwd.Device";
const STATION: &str = "net.connman.iwd.Station";
const NETWORK: &str = "net.connman.iwd.Network";
const AGENT_PATH: &str = "/org/summony/WifiAgent";

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedVariant>>>;

async fn device_path(conn: &zbus::Connection) -> Result<OwnedObjectPath, String> {
    let manager = zbus::Proxy::new(conn, SERVICE, "/", "org.freedesktop.DBus.ObjectManager")
        .await
        .map_err(|error| error.to_string())?;
    let objects: ManagedObjects = manager
        .call("GetManagedObjects", &())
        .await
        .map_err(|error| error.to_string())?;
    objects
        .into_iter()
        .find_map(|(path, interfaces)| interfaces.contains_key(DEVICE).then_some(path))
        .ok_or_else(|| "No iwd Wi-Fi device available".to_string())
}

pub(super) async fn read_state(conn: &zbus::Connection) -> Result<WifiState, String> {
    let path = device_path(conn).await?;
    let device = zbus::Proxy::new(conn, SERVICE, path.as_str(), DEVICE)
        .await
        .map_err(|error| error.to_string())?;
    let wireless_enabled: bool = device
        .get_property("Powered")
        .await
        .map_err(|error| error.to_string())?;
    let mut current = None;
    let mut networks = Vec::new();
    if wireless_enabled {
        let station = zbus::Proxy::new(conn, SERVICE, path.as_str(), STATION)
            .await
            .map_err(|error| error.to_string())?;
        let station_state: String = station
            .get_property("State")
            .await
            .map_err(|error| error.to_string())?;
        let ordered: Vec<(OwnedObjectPath, i16)> = station
            .call("GetOrderedNetworks", &())
            .await
            .map_err(|error| error.to_string())?;
        for (path, signal) in ordered {
            let network = zbus::Proxy::new(conn, SERVICE, path.as_str(), NETWORK)
                .await
                .map_err(|error| error.to_string())?;
            let ssid: String = network
                .get_property("Name")
                .await
                .map_err(|error| error.to_string())?;
            let kind: String = network
                .get_property("Type")
                .await
                .map_err(|error| error.to_string())?;
            let connected: bool = network
                .get_property("Connected")
                .await
                .map_err(|error| error.to_string())?;
            if connected && (station_state == "connected" || station_state == "roaming") {
                current = Some(ssid.clone());
            }
            networks.push(NetworkInfo {
                ssid,
                strength: signal_strength(signal),
                locked: kind != "open",
            });
        }
    }
    Ok(WifiState {
        wireless_enabled,
        current,
        networks,
    })
}

fn signal_strength(signal: i16) -> u8 {
    ((i32::from(signal) + 10_000) / 100).clamp(0, 100) as u8
}

pub(super) async fn set_radio(conn: &zbus::Connection, enabled: bool) -> Result<(), String> {
    let path = device_path(conn).await?;
    let device = zbus::Proxy::new(conn, SERVICE, path.as_str(), DEVICE)
        .await
        .map_err(|error| error.to_string())?;
    device
        .set_property("Powered", enabled)
        .await
        .map_err(|error| error.to_string())
}

pub(super) async fn scan(conn: &zbus::Connection) -> Result<(), String> {
    let path = device_path(conn).await?;
    let station = zbus::Proxy::new(conn, SERVICE, path.as_str(), STATION)
        .await
        .map_err(|error| error.to_string())?;
    station
        .call("Scan", &())
        .await
        .map_err(|error| error.to_string())
}

struct Agent {
    network: OwnedObjectPath,
    owner: String,
    passphrase: String,
}

#[zbus::interface(name = "net.connman.iwd.Agent")]
impl Agent {
    fn request_passphrase(
        &self,
        network: OwnedObjectPath,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<String> {
        if network != self.network
            || header.sender().map(|name| name.as_str()) != Some(self.owner.as_str())
        {
            return Err(zbus::fdo::Error::AccessDenied(
                "Unexpected credential request".into(),
            ));
        }
        Ok(self.passphrase.clone())
    }

    fn release(&self) {}

    fn cancel(&self, _reason: &str) {}
}

pub(super) async fn connect_network(
    conn: &zbus::Connection,
    ssid: &str,
    passphrase: Option<&str>,
) -> Result<(), String> {
    let device = device_path(conn).await?;
    let station = zbus::Proxy::new(conn, SERVICE, device.as_str(), STATION)
        .await
        .map_err(|error| error.to_string())?;
    let ordered: Vec<(OwnedObjectPath, i16)> = station
        .call("GetOrderedNetworks", &())
        .await
        .map_err(|error| error.to_string())?;
    let mut selected = None;
    for (path, _) in ordered {
        let network = zbus::Proxy::new(conn, SERVICE, path.as_str(), NETWORK)
            .await
            .map_err(|error| error.to_string())?;
        let name: String = network
            .get_property("Name")
            .await
            .map_err(|error| error.to_string())?;
        let kind: String = network
            .get_property("Type")
            .await
            .map_err(|error| error.to_string())?;
        if name == ssid && (kind == "open") == passphrase.is_none() {
            if kind != "open" && kind != "psk" {
                return Err(format!(
                    "iwd network type {kind} is not supported by this password prompt"
                ));
            }
            selected = Some(path);
            break;
        }
    }
    let path = selected.ok_or_else(|| "Network is no longer available".to_string())?;
    let network = zbus::Proxy::new(conn, SERVICE, path.as_str(), NETWORK)
        .await
        .map_err(|error| error.to_string())?;
    let Some(passphrase) = passphrase else {
        return network
            .call("Connect", &())
            .await
            .map_err(|error| error.to_string());
    };

    let bus = zbus::fdo::DBusProxy::new(conn)
        .await
        .map_err(|error| error.to_string())?;
    let owner = bus
        .get_name_owner(
            SERVICE
                .try_into()
                .map_err(|error: zbus::Error| error.to_string())?,
        )
        .await
        .map_err(|error| error.to_string())?
        .to_string();
    let manager = zbus::Proxy::new(
        conn,
        SERVICE,
        "/net/connman/iwd",
        "net.connman.iwd.AgentManager",
    )
    .await
    .map_err(|error| error.to_string())?;
    let agent_path =
        zbus::wire::ObjectPath::try_from(AGENT_PATH).map_err(|error| error.to_string())?;
    conn.object_server()
        .at(
            AGENT_PATH,
            Agent {
                network: path.clone(),
                owner,
                passphrase: passphrase.to_string(),
            },
        )
        .await
        .map_err(|error| error.to_string())?;
    let registered: Result<(), zbus::Error> =
        manager.call("RegisterAgent", &(agent_path.clone(),)).await;
    let result = match registered {
        Ok(()) => {
            let result = network
                .call("Connect", &())
                .await
                .map_err(|error| error.to_string());
            let _: Result<(), _> = manager.call("UnregisterAgent", &(agent_path,)).await;
            result
        }
        Err(error) => Err(format!(
            "Could not register iwd password agent (another app may be using it): {error}"
        )),
    };
    let _ = conn.object_server().remove::<Agent, _>(AGENT_PATH).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    const DEVICE_PATH: &str = "/net/connman/iwd/0/1";
    const NETWORK_PATH: &str = "/net/connman/iwd/0/1/test_psk";
    type RegisteredAgent = Arc<Mutex<Option<(String, OwnedObjectPath)>>>;

    struct ObjectManager;

    #[zbus::interface(name = "org.freedesktop.DBus.ObjectManager")]
    impl ObjectManager {
        fn get_managed_objects(&self) -> ManagedObjects {
            let mut interfaces = HashMap::new();
            interfaces.insert(DEVICE.to_string(), HashMap::new());
            HashMap::from([(DEVICE_PATH.try_into().unwrap(), interfaces)])
        }
    }

    struct Device(Arc<AtomicBool>);

    #[zbus::interface(name = "net.connman.iwd.Device")]
    impl Device {
        #[zbus(property)]
        fn powered(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }

        #[zbus(property)]
        fn set_powered(&self, powered: bool) {
            self.0.store(powered, Ordering::SeqCst);
        }
    }

    struct Station(Arc<AtomicUsize>);

    #[zbus::interface(name = "net.connman.iwd.Station")]
    impl Station {
        fn get_ordered_networks(&self) -> Vec<(OwnedObjectPath, i16)> {
            vec![(NETWORK_PATH.try_into().unwrap(), -5_000)]
        }

        fn scan(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        #[zbus(property)]
        fn state(&self) -> &str {
            "connected"
        }
    }

    struct Manager(RegisteredAgent);

    #[zbus::interface(name = "net.connman.iwd.AgentManager")]
    impl Manager {
        fn register_agent(
            &self,
            path: OwnedObjectPath,
            #[zbus(header)] header: zbus::message::Header<'_>,
        ) -> zbus::fdo::Result<()> {
            let mut agent = self.0.lock().unwrap();
            if agent.is_some() {
                return Err(zbus::fdo::Error::Failed("Agent already registered".into()));
            }
            *agent = Some((header.sender().unwrap().to_string(), path));
            Ok(())
        }

        fn unregister_agent(&self, _path: OwnedObjectPath) {
            *self.0.lock().unwrap() = None;
        }
    }

    struct Network(RegisteredAgent);

    #[zbus::interface(name = "net.connman.iwd.Network")]
    impl Network {
        #[zbus(property)]
        fn name(&self) -> &str {
            "TestNetwork"
        }

        #[zbus(property)]
        fn r#type(&self) -> &str {
            "psk"
        }

        #[zbus(property)]
        fn connected(&self) -> bool {
            true
        }

        async fn connect(
            &self,
            #[zbus(connection)] conn: &zbus::Connection,
        ) -> zbus::fdo::Result<()> {
            let (owner, path) = self
                .0
                .lock()
                .unwrap()
                .clone()
                .ok_or_else(|| zbus::fdo::Error::Failed("No agent".into()))?;
            let agent =
                zbus::Proxy::new(conn, owner.as_str(), path.as_str(), "net.connman.iwd.Agent")
                    .await
                    .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
            let password: String = agent
                .call(
                    "RequestPassphrase",
                    &(zbus::wire::ObjectPath::try_from(NETWORK_PATH).unwrap(),),
                )
                .await
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
            if password != "test-password" {
                return Err(zbus::fdo::Error::Failed("Bad password".into()));
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn private_bus_iwd_end_to_end() {
        if std::env::var_os("SUMMONY_TEST_IWD").is_none() {
            return;
        }
        let powered = Arc::new(AtomicBool::new(true));
        let scans = Arc::new(AtomicUsize::new(0));
        let agent: RegisteredAgent = Arc::new(Mutex::new(None));
        let _service = zbus::connection::Builder::session()
            .name(SERVICE)
            .serve_at("/", ObjectManager)
            .serve_at("/net/connman/iwd", Manager(agent.clone()))
            .serve_at(DEVICE_PATH, Device(powered.clone()))
            .serve_at(DEVICE_PATH, Station(scans.clone()))
            .serve_at(NETWORK_PATH, Network(agent.clone()))
            .build()
            .await
            .unwrap();
        let conn = zbus::Connection::session().await.unwrap();

        assert_eq!(
            super::super::read::read_state(&conn).await.unwrap_err(),
            "NetworkManager is not running"
        );

        let state = read_state(&conn).await.unwrap();
        assert!(state.wireless_enabled);
        assert_eq!(state.current.as_deref(), Some("TestNetwork"));
        assert_eq!(
            state.networks,
            vec![NetworkInfo {
                ssid: "TestNetwork".into(),
                strength: 50,
                locked: true
            }]
        );
        scan(&conn).await.unwrap();
        assert_eq!(scans.load(Ordering::SeqCst), 1);
        set_radio(&conn, false).await.unwrap();
        assert!(!read_state(&conn).await.unwrap().wireless_enabled);
        set_radio(&conn, true).await.unwrap();
        connect_network(&conn, "TestNetwork", Some("test-password"))
            .await
            .unwrap();
        assert!(agent.lock().unwrap().is_none());
        assert!(
            connect_network(&conn, "TestNetwork", Some("wrong-password"))
                .await
                .is_err()
        );
        assert!(agent.lock().unwrap().is_none());
        *agent.lock().unwrap() = Some((":1.999".into(), AGENT_PATH.try_into().unwrap()));
        let conflict = connect_network(&conn, "TestNetwork", Some("test-password"))
            .await
            .unwrap_err();
        assert!(conflict.contains("another app may be using it"));
        assert_eq!(agent.lock().unwrap().as_ref().unwrap().0, ":1.999");
        assert!(
            connect_network(&conn, "Missing", Some("test-password"))
                .await
                .is_err()
        );
    }
}
