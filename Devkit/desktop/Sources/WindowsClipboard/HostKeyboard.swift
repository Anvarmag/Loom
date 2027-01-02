#if os(Windows) && LOOM_PLATFORM_SERVICES
import CLoomHost
import HostInput
import Foundation

enum HostKeyboard {
    static let selectionDidChange = Notification.Name("WindowsClipboard.keyboardSelectionDidChange")
    static func connect() -> () -> (all: [String], selected: String?)? {
        loom_keyboard_observe { WindowsPlatform.onMain { NotificationCenter.default.post(name: HostKeyboard.selectionDidChange, object: nil) } }
        return HostInput.languages
    }
}
#endif
