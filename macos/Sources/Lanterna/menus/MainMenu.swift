import AppKit
import LanternaCore
import UniformTypeIdentifiers

/// The menu bar: builds the menus (text from `Strings`, in the interface language), enables and disables the items from
/// the playback state (`MenuRules`), keeps the track submenus current and runs the commands.
final class MainMenu: NSObject, NSMenuItemValidation, NSMenuDelegate {
    final class CommandItem: NSMenuItem {
        var command: MenuCommand?
    }

    /// An item built from the shared menu model (`MenuModel`): it carries what choosing it does.
    final class ActionItem: NSMenuItem {
        var menuAction: MenuAction?
        /// Whether the model enabled it (the validation of a menu with automatic enabling would force it on).
        var entryEnabled = true
    }

    /// Tag of the items of the Audio menu that are rebuilt each time it opens.
    static let dynamicTag = 4417

    unowned let window: PlayerWindow
    let controls: ControlsController
    let player: () -> PlayerController?
    let openFile: () -> Void
    let openPath: (String) -> Void
    /// File > Address…: asks for an address.
    let openAddressSheet: () -> Void
    let recents: RecentStore
    // The submenus below are filled when they open (`menuNeedsUpdate`), so start-up builds none of them.
    // They are made again with the whole menu bar when the interface language changes (`install`).
    var audioMenu = NSMenu()
    var subtitleMenu = NSMenu()
    var speedMenu = NSMenu()
    var repeatMenu = NSMenu()
    var rotateMenu = NSMenu()
    var logColorsMenu = NSMenu()
    var chaptersMenu = NSMenu()
    /// The Audio menu of the menu bar: its options after the tracks are made when it opens.
    var audioTopMenu: NSMenu?
    var aspectMenu = NSMenu()
    var projectionMenu = NSMenu()
    var recentMenu = NSMenu()
    var castMenu = NSMenu()
    var contextCastMenu: NSMenu?
    var sleepMenu = NSMenu()
    var introMenu = NSMenu()
    var modelLayersMenu = NSMenu()
    /// The aspect ratio forced on the video (it stays across files, as mpv keeps it).
    var aspect = AspectChoice.auto

    init(
        window: PlayerWindow, controls: ControlsController, player: @escaping () -> PlayerController?,
        openFile: @escaping () -> Void, openPath: @escaping (String) -> Void, openAddress: @escaping () -> Void = {},
        recents: RecentStore = SystemRecentStore()
    ) {
        self.window = window
        self.controls = controls
        self.player = player
        self.openFile = openFile
        self.openPath = openPath
        self.openAddressSheet = openAddress
        self.recents = recents
        super.init()
        controls.gearSource = GearSource(state: { [weak self] in self?.menuState() ?? MenuState() }, run: { [weak self] in self?.perform($0) })
    }

    // MARK: Building

    /// Builds the menu bar in the interface language. Called again after a language change: the old menus go
    /// and the new ones replace them at once.
    func install() {
        audioMenu = NSMenu(title: Strings.audioTracks)
        subtitleMenu = NSMenu(title: Strings.subtitlesMenu)
        speedMenu = NSMenu(title: Strings.speedMenu)
        repeatMenu = NSMenu(title: Strings.text(.menuRepeat))
        rotateMenu = NSMenu(title: Strings.text(.menuRotate))
        logColorsMenu = NSMenu(title: Strings.text(.menuLogColors))
        chaptersMenu = NSMenu(title: Strings.text(.accChapters))
        aspectMenu = NSMenu(title: Strings.aspectMenu)
        projectionMenu = NSMenu(title: Strings.menu360)
        recentMenu = NSMenu(title: Strings.openRecent)
        castMenu = NSMenu(title: Strings.text(.menuCast))
        sleepMenu = NSMenu(title: Strings.text(.menuSleepTimer))
        introMenu = NSMenu(title: Strings.text(.menuIntro))
        modelLayersMenu = NSMenu(title: Strings.text(.modelLayers))
        let main = NSMenu()
        main.addItem(submenu(Strings.appName) { menu in
            add(menu, Strings.about, #selector(showAbout(_:)), command: .about)
            menu.addItem(.separator())
            add(menu, Strings.settings, #selector(showSettings(_:)), command: .settings)
            menu.addItem(.separator())
            let tool = menu.addItem(
                withTitle: Strings.text(.macInstallCli), action: #selector(installCommandLineTool(_:)), keyEquivalent: "")
            tool.target = self
            menu.addItem(.separator())
            menu.addItem(withTitle: Strings.hide, action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
            let others = menu.addItem(
                withTitle: Strings.hideOthers, action: #selector(NSApplication.hideOtherApplications(_:)), keyEquivalent: "h")
            others.keyEquivalentModifierMask = [.command, .option]
            menu.addItem(withTitle: Strings.showAll, action: #selector(NSApplication.unhideAllApplications(_:)), keyEquivalent: "")
            menu.addItem(.separator())
            menu.addItem(withTitle: Strings.quit, action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        })
        main.addItem(submenu(Strings.fileMenu) { menu in
            add(menu, Strings.open, #selector(openDocument(_:)), command: .open)
            add(menu, Strings.text(.menuAddress), #selector(openAddress(_:)), command: .openAddress)
            add(menu, Strings.text(.convert), #selector(showConvert(_:)), command: .convert)
            menu.addItem(lazySubmenu(Strings.openRecent, recentMenu, command: .recentMenu))
            menu.addItem(.separator())
            add(menu, Strings.close, #selector(closeWindow(_:)), command: .close)
        })
        main.addItem(submenu(Strings.playbackMenu) { menu in
            add(menu, Strings.play, #selector(playPause(_:)), command: .playPause)
            menu.addItem(.separator())
            add(menu, Strings.seekForward(5), #selector(seekForward(_:)), command: .seekForward)
            add(menu, Strings.seekBack(5), #selector(seekBack(_:)), command: .seekBack)
            menu.addItem(.separator())
            add(menu, Strings.nextFile, #selector(nextFile(_:)), command: .nextFile)
            add(menu, Strings.previousFile, #selector(previousFile(_:)), command: .previousFile)
            add(menu, Strings.text(.slideshow), #selector(toggleSlideshow(_:)), command: .slideshow)
            add(menu, Strings.text(.motionPlay), #selector(toggleMotion(_:)), command: .motion)
            menu.addItem(.separator())
            add(menu, Strings.nextChapter, #selector(nextChapter(_:)), command: .nextChapter)
            add(menu, Strings.previousChapter, #selector(previousChapter(_:)), command: .previousChapter)
            menu.addItem(lazySubmenu(Strings.text(.accChapters), chaptersMenu, command: .chaptersMenu))
            menu.addItem(.separator())
            add(menu, Strings.speedUp, #selector(speedUp(_:)), command: .speedUp)
            add(menu, Strings.speedDown, #selector(speedDown(_:)), command: .speedDown)
            add(menu, Strings.speedNormal, #selector(speedReset(_:)), command: .speedReset)
            menu.addItem(lazySubmenu(Strings.speedMenu, speedMenu, command: .speedMenu))
            menu.addItem(.separator())
            menu.addItem(lazySubmenu(Strings.text(.menuRepeat), repeatMenu, command: .repeatMenu))
            add(menu, Strings.text(.shortcutRepeat), #selector(cycleRepeat(_:)), command: .cycleRepeat)
            menu.addItem(.separator())
            add(menu, Strings.text(.menuRepeatAb), #selector(repeatAb(_:)), command: .repeatAb)
            add(menu, Strings.text(.menuShuffle), #selector(toggleShuffle(_:)), command: .shuffle)
            add(menu, Strings.text(.playlistTitle), #selector(showPlaylist(_:)), command: .playlist)
            menu.addItem(lazySubmenu(Strings.text(.menuIntro), introMenu, command: .introMenu))
            menu.addItem(lazySubmenu(Strings.text(.menuSleepTimer), sleepMenu, command: .sleepMenu))
            add(menu, Strings.text(.remoteMenu), #selector(showPhoneRemote(_:)), command: .phoneRemote)
        })
        main.addItem(submenu(Strings.audioMenu) { menu in
            audioTopMenu = menu
            menu.delegate = self
            menu.addItem(lazySubmenu(Strings.audioTracks, audioMenu, command: .audioTracks))
            menu.addItem(.separator())
            add(menu, Strings.volumeUp, #selector(volumeUp(_:)), command: .volumeUp)
            add(menu, Strings.volumeDown, #selector(volumeDown(_:)), command: .volumeDown)
            add(menu, Strings.muteItem, #selector(toggleMute(_:)), command: .mute)
        })
        let subtitles = NSMenuItem(title: Strings.subtitlesMenu, action: nil, keyEquivalent: "")
        subtitleMenu.delegate = self
        subtitleMenu.autoenablesItems = false
        subtitles.submenu = subtitleMenu
        main.addItem(subtitles)
        main.addItem(submenu(Strings.videoMenu) { menu in
            add(menu, Strings.fullscreen, #selector(toggleFullscreen(_:)), command: .fullscreen)
            add(menu, Strings.screenshot, #selector(takeScreenshot(_:)), command: .screenshot)
            add(menu, Strings.text(.statisticsTitle), #selector(showStatistics(_:)), command: .statistics)
            add(menu, Strings.pictureInPicture, #selector(togglePip(_:)), command: .pictureInPicture)
            menu.addItem(lazySubmenu(Strings.text(.menuCast), castMenu, command: .castMenu))
            menu.addItem(.separator())
            menu.addItem(lazySubmenu(Strings.aspectMenu, aspectMenu, command: .aspectMenu))
            add(menu, Strings.text(.menuFillScreen), #selector(toggleFillScreen(_:)), command: .fillScreen)
            menu.addItem(lazySubmenu(Strings.text(.menuRotate), rotateMenu, command: .rotateMenu))
            menu.addItem(submenu(Strings.text(.menuZoom)) { zoom in
                add(zoom, Strings.text(.zoomFit), #selector(imageFit(_:)), command: .zoomFit)
                add(zoom, Strings.text(.zoomActual), #selector(imageActualSize(_:)), command: .zoomActual)
                zoom.addItem(.separator())
                add(zoom, Strings.text(.shortcutZoomIn), #selector(imageZoomIn(_:)), command: .zoomIn)
                add(zoom, Strings.text(.shortcutZoomOut), #selector(imageZoomOut(_:)), command: .zoomOut)
            })
            add(menu, Strings.text(.imageInfo), #selector(showImageInfo(_:)), command: .imageInfo)
            add(menu, Strings.text(.editPicture), #selector(editPicture(_:)), command: .editPicture)
            menu.addItem(submenu(Strings.text(.modelFiles)) { model in
                add(model, Strings.resetView, #selector(modelResetView(_:)), command: .modelResetView)
                add(model, Strings.text(.modelAutoRotate), #selector(modelAutoRotate(_:)), command: .modelAutoRotate)
                add(model, Strings.text(.modelWireframe), #selector(modelWireframe(_:)), command: .modelWireframe)
                model.addItem(lazySubmenu(Strings.text(.modelLayers), modelLayersMenu, command: .modelLayersMenu))
            })
            menu.addItem(lazySubmenu(Strings.text(.menuLogColors), logColorsMenu, command: .logColorsMenu))
            menu.addItem(lazySubmenu(Strings.menu360, projectionMenu, command: .projectionMenu))
        })
        let windowMenu = submenu(Strings.windowMenu) { menu in
            menu.addItem(withTitle: Strings.minimize, action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
            menu.addItem(withTitle: Strings.zoom, action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
            menu.addItem(.separator())
            menu.addItem(withTitle: Strings.bringAllToFront, action: #selector(NSApplication.arrangeInFront(_:)), keyEquivalent: "")
            menu.addItem(.separator())
            add(menu, Strings.alwaysOnTop, #selector(toggleTopmost(_:)), command: .alwaysOnTop)
        }
        main.addItem(windowMenu)
        let help = submenu(Strings.helpMenu) { menu in
            add(menu, Strings.text(.shortcutsTitle), #selector(showShortcuts(_:)), command: .shortcuts)
        }
        main.addItem(help)
        NSApp.mainMenu = main
        NSApp.windowsMenu = windowMenu.submenu
        NSApp.helpMenu = help.submenu
    }

    /// A submenu whose items are built when it opens; its parent item is enabled by `MenuRules`.
    private func lazySubmenu(_ title: String, _ menu: NSMenu, command: MenuCommand) -> NSMenuItem {
        // The parent needs an action to be enabled by validation; it does nothing.
        let parent = CommandItem(title: title, action: #selector(openSubmenu(_:)), keyEquivalent: "")
        parent.command = command
        parent.target = self
        menu.delegate = self
        menu.autoenablesItems = false
        parent.submenu = menu
        return parent
    }

    private func submenu(_ title: String, _ fill: (NSMenu) -> Void) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        let menu = NSMenu(title: title)
        menu.autoenablesItems = true
        fill(menu)
        item.submenu = menu
        return item
    }

    /// Adds a command. Its key comes from the core's keyboard table, the one the shortcuts panel lists.
    @discardableResult
    private func add(_ menu: NSMenu, _ title: String, _ action: Selector, command: MenuCommand) -> NSMenuItem {
        let key = MenuKey.of(command)
        let item = CommandItem(title: title, action: action, keyEquivalent: key?.key ?? "")
        item.command = command
        item.target = self
        // A bare key (arrows, Space, brackets) has no modifier; AppKit defaults to ⌘.
        if let key { item.keyEquivalentModifierMask = key.modifiers }
        menu.addItem(item)
        return item
    }
}
