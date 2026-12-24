use super::*;
use std::cell::Cell;
use std::time::Instant;

#[test]
fn without_an_answer_no_screen_reader_is_assumed() {
    assert!(!ScreenReader::default().runs());
}

const STATUS: &str = r#"<node><interface name="org.a11y.Status">
    <property name="ScreenReaderEnabled" type="b" access="read"/>
</interface></node>"#;

fn connect(address: &str) -> gio::DBusConnection {
    gio::DBusConnection::for_address_sync(
        address,
        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
        gio::Cancellable::NONE,
    )
    .expect("the private bus")
}

/// The desktop's side: the service with its property.
struct Desktop {
    bus: gio::DBusConnection,
    on: Rc<Cell<bool>>,
}

impl Desktop {
    fn start(address: &str, on: bool) -> Desktop {
        let bus = connect(address);
        let on = Rc::new(Cell::new(on));
        let info = gio::DBusNodeInfo::for_xml(STATUS).unwrap();
        let answer = Rc::clone(&on);
        bus.register_object(PATH, &info.lookup_interface(INTERFACE).unwrap())
            .property(move |_, _, _, _, _| answer.get().to_variant())
            .build()
            .unwrap();
        gio::bus_own_name_on_connection(
            &bus,
            NAME,
            gio::BusNameOwnerFlags::NONE,
            |_, _| {},
            |_, _| {},
        );
        Desktop { bus, on }
    }

    fn set(&self, on: bool) {
        self.on.set(on);
        let changed = glib::VariantDict::new(None);
        changed.insert(PROPERTY, on);
        let body = (INTERFACE, changed, Vec::<String>::new()).to_variant();
        self.bus
            .emit_signal(
                None,
                PATH,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                Some(&body),
            )
            .unwrap();
    }
}

/// Runs the loop until `done`, for at most ten seconds.
fn wait(context: &glib::MainContext, done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() && Instant::now() < end {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
    done()
}

#[test]
fn a_reader_is_seen_when_its_service_comes_and_when_it_stops() {
    if glib::find_program_in_path("dbus-daemon").is_none() {
        eprintln!("SKIPPED: no dbus-daemon");
        return;
    }
    let private = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    private.up();
    let address = private.bus_address().unwrap().to_string();
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let bus = connect(&address);
            let reader = ScreenReader::default();
            *reader.status.borrow_mut() = Some(context.block_on(follow(&bus)).unwrap());
            assert!(!reader.runs(), "no service yet");

            let desktop = Desktop::start(&address, true);
            assert!(wait(&context, || reader.runs()), "the service started");
            desktop.set(false);
            assert!(wait(&context, || !reader.runs()), "the reader stopped");
            desktop.set(true);
            assert!(wait(&context, || reader.runs()), "and runs again");
        })
        .unwrap();
    private.down();
}
