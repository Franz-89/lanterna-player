import AppKit
import LanternaCore

extension AppDelegate {
    /// File > Address… (⌘L): asks for an address in a sheet. A second request while the sheet is open does nothing.
    func openAddressSheet() {
        guard !addressSheetOpen, window.attachedSheet == nil else { return }
        controls?.dismissTransient()
        addressSheetOpen = true
        AddressDialog.present(on: window) { [weak self] input in
            guard let self else { return }
            addressSheetOpen = false
            if let input { openAddress(input) }
        }
    }

    /// ⌘V on the video or the start screen: plays the address that was copied. Text in a field keeps its own paste
    /// (the key never reaches here then).
    func pasteAddress() {
        guard window.attachedSheet == nil, let text = pasteboard.string(forType: .string) else { return }
        openAddress(text)
    }

    /// Plays what the user typed or pasted when it is a direct HTTP or HTTPS address; any other text, or another
    /// kind of address (`file:`, `ftp:`...), leaves what plays alone and says so.
    func openAddress(_ input: String) {
        guard let address = parseAddress(input: input) else {
            controls?.showError(Strings.text(.addressInvalid))
            return
        }
        // As on Windows, a side panel makes room for the address that opens. The photo editor asks first (`open`).
        if controls?.isEditing != true { controls?.settingsPanel?.close() }
        open(.single(address))
        window.makeKeyAndOrderFront(nil)
    }
}
