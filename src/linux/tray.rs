//! The tray icon (org.kde.StatusNotifierItem) and its menu (com.canonical.dbusmenu), served on the session bus.
//! KDE Plasma supports both directly; GNOME needs the AppIndicator extension.

use super::dbus::wire::Reader;
use super::dbus::{Connection, Message, Writer};
use crate::common::graphics::{self, Gauge};

pub const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const ITEM_INTERFACE: &str = "org.kde.StatusNotifierItem";
const MENU_INTERFACE: &str = "com.canonical.dbusmenu";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const INTROSPECTABLE: &str = "org.freedesktop.DBus.Introspectable";
const PEER: &str = "org.freedesktop.DBus.Peer";

/// Hosts pick the size closest to their panel; they scale the rest.
const ICON_SIZES: [i32; 4] = [16, 22, 32, 48];

const MENU_NAME: i32 = 1;
const MENU_DETAIL: i32 = 2;
const MENU_REFRESH: i32 = 3;
const MENU_AUTOSTART: i32 = 4;
const MENU_EXIT: i32 = 5;
const MENU_SEPARATOR_1: i32 = 6;
const MENU_SEPARATOR_2: i32 = 7;
const MENU_ORDER: [i32; 7] = [MENU_NAME, MENU_DETAIL, MENU_SEPARATOR_1, MENU_REFRESH, MENU_AUTOSTART, MENU_SEPARATOR_2, MENU_EXIT];

pub enum Action {
    ShowDetails,
    Refresh,
    ToggleAutostart,
    Exit,
}

#[derive(Clone, Default, PartialEq)]
pub struct View {
    pub gauge: Gauge,
    pub name: String,
    /// "85%, on battery, updated 14:20"
    pub detail: String,
    pub autostart: bool,
}

pub struct Tray {
    view: View,
    revision: u32,
}

impl Tray {
    pub fn new(view: View) -> Tray {
        Tray { view, revision: 1 }
    }

    /// Tells the hosts what changed.
    pub fn update(&mut self, bus: &mut Connection, view: View) {
        if view == self.view {
            return;
        }
        let previous = std::mem::replace(&mut self.view, view);
        if previous.gauge != self.view.gauge {
            bus.signal(ITEM_PATH, ITEM_INTERFACE, "NewIcon", "", Writer::default());
        }
        if (&previous.name, &previous.detail) != (&self.view.name, &self.view.detail) {
            bus.signal(ITEM_PATH, ITEM_INTERFACE, "NewToolTip", "", Writer::default());
        }
        if (&previous.name, &previous.detail, previous.autostart) != (&self.view.name, &self.view.detail, self.view.autostart) {
            self.revision += 1;
            let mut body = Writer::default();
            body.u32(self.revision);
            body.i32(0);
            bus.signal(MENU_PATH, MENU_INTERFACE, "LayoutUpdated", "ui", body);
        }
    }

    /// Answers a method call. Returns what the user asked for, if anything.
    pub fn handle(&mut self, bus: &mut Connection, call: &Message) -> Option<Action> {
        let interface = call.interface.as_deref().unwrap_or_default();
        let member = call.member.as_deref().unwrap_or_default();
        let path = call.path.as_deref().unwrap_or_default();
        match (interface, member) {
            (INTROSPECTABLE, "Introspect") => {
                let mut body = Writer::default();
                body.str(introspection(path));
                bus.reply(call, "s", body);
                None
            }
            (PEER, "Ping") => {
                bus.reply(call, "", Writer::default());
                None
            }
            (PEER, "GetMachineId") => {
                let mut body = Writer::default();
                body.str(std::fs::read_to_string("/etc/machine-id").unwrap_or_default().trim());
                bus.reply(call, "s", body);
                None
            }
            _ if path == ITEM_PATH => self.handle_item(bus, call, interface, member),
            _ if path == MENU_PATH => self.handle_menu(bus, call, interface, member),
            _ => {
                bus.error(call, "org.freedesktop.DBus.Error.UnknownObject", "No such object");
                None
            }
        }
    }

    fn handle_item(&mut self, bus: &mut Connection, call: &Message, interface: &str, member: &str) -> Option<Action> {
        match (interface, member) {
            (PROPERTIES, "Get") => {
                let mut args = call.body();
                let (_, name) = (args.str()?, args.str()?);
                let mut body = Writer::default();
                if self.item_property(&mut body, name) {
                    bus.reply(call, "v", body);
                } else {
                    bus.error(call, "org.freedesktop.DBus.Error.UnknownProperty", "No such property");
                }
                None
            }
            (PROPERTIES, "GetAll") => {
                let mut body = Writer::default();
                body.array(8, |entries| {
                    for name in ITEM_PROPERTIES {
                        entries.structure();
                        entries.str(name);
                        self.item_property(entries, name);
                    }
                });
                bus.reply(call, "a{sv}", body);
                None
            }
            (ITEM_INTERFACE, "Activate" | "SecondaryActivate") => {
                bus.reply(call, "", Writer::default());
                Some(Action::ShowDetails)
            }
            (ITEM_INTERFACE, "ContextMenu" | "Scroll" | "ProvideXdgActivationToken") => {
                bus.reply(call, "", Writer::default());
                None
            }
            _ => {
                bus.error(call, "org.freedesktop.DBus.Error.UnknownMethod", "No such method");
                None
            }
        }
    }

    /// Writes the property as a variant; false if there is no such property.
    fn item_property(&self, writer: &mut Writer, name: &str) -> bool {
        match name {
            "Category" => writer.variant("s", |value| value.str("Hardware")),
            "Id" => writer.variant("s", |value| value.str("razer-battery-tray")),
            "Title" => writer.variant("s", |value| value.str("Razer mouse battery")),
            "Status" => writer.variant("s", |value| value.str("Active")),
            "WindowId" => writer.variant("i", |value| value.i32(0)),
            "IconName" | "OverlayIconName" | "AttentionIconName" | "AttentionMovieName" | "IconThemePath" => {
                writer.variant("s", |value| value.str(""))
            }
            "IconPixmap" => writer.variant("a(iiay)", |value| write_pixmaps(value, &self.view.gauge)),
            "OverlayIconPixmap" | "AttentionIconPixmap" => writer.variant("a(iiay)", |value| value.array(8, |_| {})),
            "ToolTip" => writer.variant("(sa(iiay)ss)", |value| {
                value.structure();
                value.str("");
                value.array(8, |_| {});
                value.str(&self.view.name);
                value.str(&self.view.detail);
            }),
            "ItemIsMenu" => writer.variant("b", |value| value.bool(false)),
            "Menu" => writer.variant("o", |value| value.str(MENU_PATH)),
            _ => return false,
        }
        true
    }

    fn handle_menu(&mut self, bus: &mut Connection, call: &Message, interface: &str, member: &str) -> Option<Action> {
        match (interface, member) {
            (PROPERTIES, "Get") => {
                let mut args = call.body();
                let (_, name) = (args.str()?, args.str()?);
                let mut body = Writer::default();
                if menu_property(&mut body, name) {
                    bus.reply(call, "v", body);
                } else {
                    bus.error(call, "org.freedesktop.DBus.Error.UnknownProperty", "No such property");
                }
                None
            }
            (PROPERTIES, "GetAll") => {
                let mut body = Writer::default();
                body.array(8, |entries| {
                    for name in MENU_PROPERTIES {
                        entries.structure();
                        entries.str(name);
                        menu_property(entries, name);
                    }
                });
                bus.reply(call, "a{sv}", body);
                None
            }
            (MENU_INTERFACE, "GetLayout") => {
                let parent = call.body().i32()?;
                let mut body = Writer::default();
                body.u32(self.revision);
                if parent == 0 {
                    self.write_root(&mut body);
                } else {
                    self.write_item(&mut body, parent);
                }
                bus.reply(call, "u(ia{sv}av)", body);
                None
            }
            (MENU_INTERFACE, "GetGroupProperties") => {
                let mut args = call.body();
                let end = args.array(4)?;
                let mut ids = Vec::new();
                while args.pos < end {
                    ids.push(args.i32()?);
                }
                if ids.is_empty() {
                    ids = MENU_ORDER.to_vec();
                }
                let mut body = Writer::default();
                body.array(8, |items| {
                    for id in ids.into_iter().filter(|id| MENU_ORDER.contains(id)) {
                        items.structure();
                        items.i32(id);
                        self.write_item_properties(items, id);
                    }
                });
                bus.reply(call, "a(ia{sv})", body);
                None
            }
            (MENU_INTERFACE, "GetProperty") => {
                let mut args = call.body();
                let (id, name) = (args.i32()?, args.str()?);
                let mut body = Writer::default();
                let label = self.label(id);
                match name {
                    "label" => body.variant("s", |value| value.str(&label)),
                    "enabled" => body.variant("b", |value| value.bool(self.enabled(id))),
                    _ => body.variant("s", |value| value.str("")),
                }
                bus.reply(call, "v", body);
                None
            }
            (MENU_INTERFACE, "Event") => {
                let mut args = call.body();
                let (id, event) = (args.i32()?, args.str()?);
                bus.reply(call, "", Writer::default());
                (event == "clicked").then(|| action(id)).flatten()
            }
            (MENU_INTERFACE, "EventGroup") => {
                let clicked = first_click(call.body());
                let mut body = Writer::default();
                body.array(4, |_| {});
                bus.reply(call, "ai", body);
                clicked.and_then(action)
            }
            (MENU_INTERFACE, "AboutToShow") => {
                let mut body = Writer::default();
                body.bool(false);
                bus.reply(call, "b", body);
                None
            }
            (MENU_INTERFACE, "AboutToShowGroup") => {
                let mut body = Writer::default();
                body.array(4, |_| {});
                body.array(4, |_| {});
                bus.reply(call, "aiai", body);
                None
            }
            _ => {
                bus.error(call, "org.freedesktop.DBus.Error.UnknownMethod", "No such method");
                None
            }
        }
    }

    fn write_root(&self, writer: &mut Writer) {
        writer.structure();
        writer.i32(0);
        writer.array(8, |properties| properties.entry("children-display", "s", |value| value.str("submenu")));
        writer.array(1, |children| {
            for id in MENU_ORDER {
                children.variant("(ia{sv}av)", |child| self.write_item(child, id));
            }
        });
    }

    fn write_item(&self, writer: &mut Writer, id: i32) {
        writer.structure();
        writer.i32(id);
        self.write_item_properties(writer, id);
        writer.array(1, |_| {});
    }

    fn write_item_properties(&self, writer: &mut Writer, id: i32) {
        writer.array(8, |properties| {
            if matches!(id, MENU_SEPARATOR_1 | MENU_SEPARATOR_2) {
                properties.entry("type", "s", |value| value.str("separator"));
                return;
            }
            properties.entry("label", "s", |value| value.str(&self.label(id)));
            if !self.enabled(id) {
                properties.entry("enabled", "b", |value| value.bool(false));
            }
            if id == MENU_AUTOSTART {
                properties.entry("toggle-type", "s", |value| value.str("checkmark"));
                properties.entry("toggle-state", "i", |value| value.i32(i32::from(self.view.autostart)));
            }
        });
    }

    fn label(&self, id: i32) -> String {
        let label = match id {
            MENU_NAME => &self.view.name,
            MENU_DETAIL => &self.view.detail,
            MENU_REFRESH => "Refresh now",
            MENU_AUTOSTART => "Start on login",
            MENU_EXIT => "Exit",
            _ => "",
        };
        // An underscore marks a keyboard mnemonic; double it to show it literally.
        label.replace('_', "__")
    }

    fn enabled(&self, id: i32) -> bool {
        !matches!(id, MENU_NAME | MENU_DETAIL)
    }
}

/// The first "clicked" item in an EventGroup's a(isvu) argument.
fn first_click(mut args: Reader) -> Option<i32> {
    let end = args.array(8)?;
    while args.pos < end {
        args.align(8)?;
        let (id, event) = (args.i32()?, args.str()?);
        args.skip_all("vu")?;
        if event == "clicked" {
            return Some(id);
        }
    }
    None
}

fn action(id: i32) -> Option<Action> {
    match id {
        MENU_NAME | MENU_DETAIL => Some(Action::ShowDetails),
        MENU_REFRESH => Some(Action::Refresh),
        MENU_AUTOSTART => Some(Action::ToggleAutostart),
        MENU_EXIT => Some(Action::Exit),
        _ => None,
    }
}

const ITEM_PROPERTIES: [&str; 16] = [
    "Category",
    "Id",
    "Title",
    "Status",
    "WindowId",
    "IconName",
    "IconPixmap",
    "OverlayIconName",
    "OverlayIconPixmap",
    "AttentionIconName",
    "AttentionIconPixmap",
    "AttentionMovieName",
    "IconThemePath",
    "ToolTip",
    "ItemIsMenu",
    "Menu",
];

const MENU_PROPERTIES: [&str; 4] = ["Version", "TextDirection", "Status", "IconThemePath"];

fn menu_property(writer: &mut Writer, name: &str) -> bool {
    match name {
        "Version" => writer.variant("u", |value| value.u32(3)),
        "TextDirection" => writer.variant("s", |value| value.str("ltr")),
        "Status" => writer.variant("s", |value| value.str("normal")),
        "IconThemePath" => writer.variant("as", |value| value.array(4, |_| {})),
        _ => return false,
    }
    true
}

/// a(iiay): ARGB32 pixels in network byte order, straight alpha.
fn write_pixmaps(writer: &mut Writer, gauge: &Gauge) {
    writer.array(8, |pixmaps| {
        for size in ICON_SIZES {
            let pixels = graphics::mouse_gauge(size, gauge);
            pixmaps.structure();
            pixmaps.i32(pixels.width);
            pixmaps.i32(pixels.height);
            pixmaps.array(1, |bytes| {
                for pixel in &pixels.data {
                    bytes.buf.extend(pixel.to_be_bytes());
                }
            });
        }
    });
}

fn introspection(path: &str) -> &'static str {
    match path {
        ITEM_PATH => ITEM_XML,
        MENU_PATH => MENU_XML,
        _ => ROOT_XML,
    }
}

const ROOT_XML: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node><node name="StatusNotifierItem"/><node name="MenuBar"/></node>"#;

const ITEM_XML: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
 <interface name="org.kde.StatusNotifierItem">
  <property name="Category" type="s" access="read"/>
  <property name="Id" type="s" access="read"/>
  <property name="Title" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="WindowId" type="i" access="read"/>
  <property name="IconName" type="s" access="read"/>
  <property name="IconPixmap" type="a(iiay)" access="read"/>
  <property name="OverlayIconName" type="s" access="read"/>
  <property name="OverlayIconPixmap" type="a(iiay)" access="read"/>
  <property name="AttentionIconName" type="s" access="read"/>
  <property name="AttentionIconPixmap" type="a(iiay)" access="read"/>
  <property name="AttentionMovieName" type="s" access="read"/>
  <property name="IconThemePath" type="s" access="read"/>
  <property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
  <property name="ItemIsMenu" type="b" access="read"/>
  <property name="Menu" type="o" access="read"/>
  <method name="ContextMenu"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
  <method name="Activate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
  <method name="SecondaryActivate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
  <method name="Scroll"><arg name="delta" type="i" direction="in"/><arg name="orientation" type="s" direction="in"/></method>
  <signal name="NewTitle"/>
  <signal name="NewIcon"/>
  <signal name="NewAttentionIcon"/>
  <signal name="NewOverlayIcon"/>
  <signal name="NewToolTip"/>
  <signal name="NewStatus"><arg name="status" type="s"/></signal>
 </interface>
 <interface name="org.freedesktop.DBus.Properties">
  <method name="Get"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
  <method name="GetAll"><arg type="s" direction="in"/><arg type="a{sv}" direction="out"/></method>
 </interface>
 <interface name="org.freedesktop.DBus.Introspectable">
  <method name="Introspect"><arg type="s" direction="out"/></method>
 </interface>
</node>"#;

const MENU_XML: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
 <interface name="com.canonical.dbusmenu">
  <property name="Version" type="u" access="read"/>
  <property name="TextDirection" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="IconThemePath" type="as" access="read"/>
  <method name="GetLayout">
   <arg type="i" name="parentId" direction="in"/><arg type="i" name="recursionDepth" direction="in"/>
   <arg type="as" name="propertyNames" direction="in"/><arg type="u" name="revision" direction="out"/>
   <arg type="(ia{sv}av)" name="layout" direction="out"/>
  </method>
  <method name="GetGroupProperties">
   <arg type="ai" name="ids" direction="in"/><arg type="as" name="propertyNames" direction="in"/>
   <arg type="a(ia{sv})" name="properties" direction="out"/>
  </method>
  <method name="GetProperty">
   <arg type="i" name="id" direction="in"/><arg type="s" name="name" direction="in"/><arg type="v" name="value" direction="out"/>
  </method>
  <method name="Event">
   <arg type="i" name="id" direction="in"/><arg type="s" name="eventId" direction="in"/>
   <arg type="v" name="data" direction="in"/><arg type="u" name="timestamp" direction="in"/>
  </method>
  <method name="EventGroup">
   <arg type="a(isvu)" name="events" direction="in"/><arg type="ai" name="idErrors" direction="out"/>
  </method>
  <method name="AboutToShow"><arg type="i" name="id" direction="in"/><arg type="b" name="needUpdate" direction="out"/></method>
  <method name="AboutToShowGroup">
   <arg type="ai" name="ids" direction="in"/><arg type="ai" name="updatesNeeded" direction="out"/>
   <arg type="ai" name="idErrors" direction="out"/>
  </method>
  <signal name="ItemsPropertiesUpdated">
   <arg type="a(ia{sv})" name="updatedProps"/><arg type="a(ias)" name="removedProps"/>
  </signal>
  <signal name="LayoutUpdated"><arg type="u" name="revision"/><arg type="i" name="parent"/></signal>
  <signal name="ItemActivationRequested"><arg type="i" name="id"/><arg type="u" name="timestamp"/></signal>
 </interface>
 <interface name="org.freedesktop.DBus.Properties">
  <method name="Get"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
  <method name="GetAll"><arg type="s" direction="in"/><arg type="a{sv}" direction="out"/></method>
 </interface>
 <interface name="org.freedesktop.DBus.Introspectable">
  <method name="Introspect"><arg type="s" direction="out"/></method>
 </interface>
</node>"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn tray() -> Tray {
        Tray::new(View { gauge: Gauge::default(), name: "Mouse_X".into(), detail: "85%".into(), autostart: true })
    }

    #[test]
    fn layout_has_all_items_in_order() {
        let mut writer = Writer::default();
        tray().write_root(&mut writer);

        let mut reader = Reader::new(&writer.buf);
        reader.align(8).unwrap();
        assert_eq!(reader.i32(), Some(0));
        reader.skip("a{sv}").unwrap();
        let end = reader.array(1).unwrap();
        let mut ids = Vec::new();
        while reader.pos < end {
            assert_eq!(reader.signature(), Some("(ia{sv}av)"));
            reader.align(8).unwrap();
            ids.push(reader.i32().unwrap());
            reader.skip_all("a{sv}av").unwrap();
        }
        assert_eq!(ids, MENU_ORDER);
        assert_eq!(reader.pos, writer.buf.len());
    }

    #[test]
    fn event_group_finds_first_click() {
        let mut writer = Writer::default();
        writer.array(8, |events| {
            for (id, event) in [(MENU_REFRESH, "hovered"), (MENU_EXIT, "clicked"), (MENU_REFRESH, "clicked")] {
                events.structure();
                events.i32(id);
                events.str(event);
                events.variant("s", |value| value.str("x"));
                events.u32(7);
            }
        });
        assert_eq!(first_click(Reader::new(&writer.buf)), Some(MENU_EXIT));
    }

    #[test]
    fn labels_escape_underscores() {
        assert_eq!(tray().label(MENU_NAME), "Mouse__X");
    }

    #[test]
    fn every_item_property_has_a_value() {
        let tray = tray();
        for name in ITEM_PROPERTIES {
            let mut writer = Writer::default();
            assert!(tray.item_property(&mut writer, name), "{name}");
            let mut reader = Reader::new(&writer.buf);
            assert_eq!(reader.skip("v"), Some(""), "{name}");
            assert_eq!(reader.pos, writer.buf.len(), "{name}");
        }
    }

    #[test]
    fn pixmaps_are_argb_big_endian() {
        let gauge = Gauge { level: Some(100), charging: false, outline: 0xFFFFFF, fill: 0xFFFFFF };
        let mut writer = Writer::default();
        write_pixmaps(&mut writer, &gauge);
        let mut reader = Reader::new(&writer.buf);
        reader.array(8).unwrap();
        assert_eq!((reader.i32(), reader.i32()), (Some(16), Some(16)));
        let end = reader.array(1).unwrap();
        assert_eq!(end - reader.pos, 16 * 16 * 4);
    }
}
