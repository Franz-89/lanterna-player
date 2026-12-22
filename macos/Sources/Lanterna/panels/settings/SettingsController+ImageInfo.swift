import AppKit

extension SettingsController {
    /// Shows the information of a picture in the panel's place (over the settings, the Statistics or another panel when
    /// one is open). The rows are the ones of `ImageInfoRows`; there is nothing to press but the close button, so the
    /// keyboard starts there.
    func openImageInfo(rows: [SettingsRow]) {
        guard let host else { return }
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        var model = SettingsPanelModel(rows: rows, height: height)
        model.isImageInfo = true
        model.focus = .close
        presentPanel(
            .imageInfo, in: host, slot: \.panel,
            make: {
                let view = SettingsPanelView(model: model)
                view.onOutcome = { [weak self] in self?.apply($0) }
                return view
            },
            reset: { $0.reset(model: model) })
    }

    /// The rows of the next picture, or the first ones: the scroll and the keyboard focus stay.
    func showImageInfo(rows: [SettingsRow]) {
        guard imageInfoOpen else { return }
        panel?.setRows(rows)
    }

    /// The interface language changed: the rows and the title are in the new language, and the settings rows stay out.
    func refreshImageInfoLanguage(rows: [SettingsRow]) {
        guard imageInfoOpen else { return }
        panel?.refreshLanguage(rows: rows)
    }
}
