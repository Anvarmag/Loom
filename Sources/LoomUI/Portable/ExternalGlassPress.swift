import LoomCore

enum LoomExternalGlassPress {
    static func element(id: String, in root: Element, isCandidate: (Element) -> Bool = { _ in true }, hasHostedGlass: (Element) -> Bool) -> Element? {
        var first: Element?
        func visit(_ element: Element) -> Element? {
            if element.style.id == id, isCandidate(element) {
                if first == nil { first = element }
                if hasHostedGlass(element) || LoomGlassTouchPlan.isInteractive(element) { return element }
            }
            for child in element.children {
                if let glass = visit(child) { return glass }
            }
            return nil
        }
        return visit(root) ?? first
    }
}
