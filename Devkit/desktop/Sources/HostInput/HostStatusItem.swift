#if os(Linux) || os(Windows)
import CLoomHost
import Foundation
import PlatformServices

public final class HostStatusItem: PlatformStatusItem {
    private static let lock = NSLock()
    private static var items: [UInt32: (owner: ObjectIdentifier, item: () -> HostStatusItem?)] = [:]

    private let connection: UInt32
    private let deliver: (@escaping () -> Void) -> Void
    private var icon = ""
    private var tooltip = ""
    private var menu: [PlatformStatusMenuItem] = []
    private var isRemoved = false

    public var onActivate: (() -> Void)?
    public var onSecondaryActivate: (() -> Void)?
    public var onMenuAction: ((String) -> Void)?

    package init(connection: UInt32 = 0, deliver: @escaping (@escaping () -> Void) -> Void) {
        self.connection = connection
        self.deliver = deliver
        guard connection != 0 else { return }
        Self.lock.withLock { Self.items[connection] = (ObjectIdentifier(self), { [weak self] in self }) }
        update {}
    }

    deinit { remove() }

    public static func connect(deliver: @escaping (@escaping () -> Void) -> Void) -> (() -> PlatformStatusItem)? {
        let connection = loom_tray_connect { connection, kind, name in
            let item = HostStatusItem.lock.withLock {
                (kind == 5 ? HostStatusItem.items.removeValue(forKey: connection) : HostStatusItem.items[connection])?.item()
            }
            item?.receive(kind, name: name.length == 0 ? "" : String(decoding: Data(bytes: name.data, count: name.length), as: UTF8.self))
        }
        return connection == 0 ? nil : { HostStatusItem(connection: connection, deliver: deliver) }
    }

    public func setIcon(_ icon: PlatformStatusIcon?) { update { self.icon = icon?.name ?? "" } }
    public func setTooltip(_ tooltip: String?) { update { self.tooltip = tooltip ?? "" } }
    public func setMenu(_ menu: [PlatformStatusMenuItem]) { update { self.menu = menu } }

    public func remove() {
        let withdraw = Self.lock.withLock {
            guard !isRemoved else { return false }
            isRemoved = true
            guard Self.items[connection]?.owner == ObjectIdentifier(self) else { return false }
            Self.items[connection] = nil
            return true
        }
        if withdraw { loom_tray_withdraw(connection) }
    }

    private func update(_ change: () -> Void) {
        let shown: (icon: String, tooltip: String, menu: [PlatformStatusMenuItem])? = Self.lock.withLock {
            guard !isRemoved else { return nil }
            change()
            return (icon, tooltip, menu)
        }
        guard let shown, connection != 0 else { return }
        let (entries, text) = Self.pack(shown.menu)
        _ = loom_tray_publish_menu(connection, "telegram", "Telegram", shown.icon, shown.tooltip, entries, entries.count, text, text.count)
    }

    package static func pack(_ menu: [PlatformStatusMenuItem]) -> (entries: [LoomTrayEntry], text: [UInt8]) {
        var entries: [LoomTrayEntry] = []
        var text: [UInt8] = []
        func append(_ rows: [PlatformStatusMenuItem]) {
            for row in rows {
                let start = text.count
                text.append(contentsOf: row.id.utf8)
                let name = LoomTrayString(start: start, end: text.count)
                text.append(contentsOf: row.title.utf8)
                entries.append(LoomTrayEntry(children: row.children.count, name: name, key: name, label: LoomTrayString(start: name.end, end: text.count),
                                             separator: row.isSeparator, checked: row.isChecked, enabled: row.isEnabled))
                append(row.children)
            }
        }
        append(menu)
        return (entries, text)
    }

    package func receive(_ kind: UInt32, name: String = "") {
        guard (2 ... 4).contains(kind) else { return }
        deliver {
            guard Self.lock.withLock({ !self.isRemoved }) else { return }
            switch kind {
            case 2: self.onActivate?()
            case 3: self.onSecondaryActivate?()
            default: self.onMenuAction?(name)
            }
        }
    }
}
#endif
