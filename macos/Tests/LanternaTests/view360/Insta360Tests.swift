import Foundation
import LanternaCore
import Testing
@testable import Lanterna

@Suite struct Insta360Tests {
    private func info(path: String = "/cam/VID_1_00_001.insv", twin: Bool = false, lens: Bool = false, preview: Bool = false) -> MediaInfo {
        MediaInfo(
            path: path, duration: 3, title: nil, kind: .video, artist: nil, album: nil, videoWidth: 1920, videoHeight: 960,
            tracks: [], chapters: [], resumePosition: nil, projection: Look360Defaults.flat,
            insta360MissingTwin: twin, insta360MissingLens: lens, insta360Preview: preview, videoRotation: 0)
    }

    @Test func noNoticeForAnOrdinaryFile() {
        #expect(Insta360Notice.text(for: info()) == nil)
    }

    @Test func thePreviewNoticeComesFirst() {
        #expect(Insta360Notice.text(for: info(twin: true, lens: true, preview: true)) == Strings.insta360Preview)
    }

    @Test func anUnusableLensIsReportedWithoutATwin() {
        #expect(Insta360Notice.text(for: info(lens: true)) == Strings.insta360MissingLens)
    }

    @Test func aTwinThatIsMissingOrUnusableIsNamed() {
        #expect(Insta360Notice.text(for: info(twin: true)) == Strings.insta360MissingTwin(file: "VID_1_10_001.insv"))
    }

    @Test func severityDecidesIconRoomAndHold() {
        #expect(NoticeSeverity.info.iconExtent == 0 && !NoticeSeverity.info.hasIcon)
        for s in [NoticeSeverity.warning, .error] {
            #expect(s.iconExtent == Theme.osdIcon + Theme.osdIconGap)
            #expect(s.hold == Theme.osdHoldNotice)
            #expect(s.pillWidth(text: 100) == NoticeSeverity.info.pillWidth(text: 100) + s.iconExtent)
        }
        #expect(NoticeSeverity.info.hold == Theme.osdHold)
        #expect(NoticeSeverity.error.pillWidth(text: 5000) == Theme.osdW)
        #expect(NoticeSeverity.warning.pillWidth(text: 5000, maxWidth: 300) == 300)
        let w = NoticeSeverity.warning.pillWidth(text: 100)
        #expect(NoticeSeverity.warning.textWidth(pill: w) == NoticeSeverity.info.textWidth(pill: w - NoticeSeverity.warning.iconExtent))
    }

    @Test func theLevelHorizonItemFollowsTheSettingAndNeedsALevellableVideo() {
        func item(_ edit: (inout MenuState) -> Void) -> (checked: Bool, enabled: Bool)? {
            var s = MenuState()
            s.hasMedia = true
            edit(&s)
            for case .item(let action, _, _, _, _, let checked, let enabled) in MenuModel.part(.projection, s) where action == .toggleLevelHorizon {
                return (checked, enabled)
            }
            return nil
        }
        #expect(item { $0.levelHorizon = true }?.enabled == false)
        #expect(item { $0.levelHorizon = true; $0.is360 = true }?.enabled == false)
        let on = item { $0.levelHorizon = true; $0.is360 = true; $0.canLevel = true }
        #expect(on?.checked == true && on?.enabled == true)
        #expect(item { $0.levelHorizon = false; $0.is360 = true; $0.canLevel = true }?.checked == false)
    }

    @Test func dualFisheyeIsASphereAndLevellableOnlyWithMotionData() {
        var p = Look360Defaults.flat
        #expect(!p.isSphere && !p.canLevel)
        p.kind = .dualFisheye
        let lens = FisheyeLens(u: 0.25, v: 0.5, radius: 0.5, yaw: 0, pitch: 0, roll: 0, halfFov: 100, k: [])
        p.lenses = DualFisheye(first: lens, second: lens, level: nil)
        #expect(p.isSphere && !p.canLevel)
        p.lenses = DualFisheye(first: lens, second: lens, level: [1, 0, 0, 0, 1, 0, 0, 0, 1])
        #expect(p.canLevel)
    }

    @Test func eacIsASphereWhoseSourceSizeComesFromItsLayout() {
        var p = Look360Defaults.flat
        p.kind = .eac
        p.eac = EacLayout(stripWidth: 4096, height: 1344, core: 1312, margin: 16, overlap: 64)
        #expect(p.isSphere && !p.canLevel)
        let fallback = CGSize(width: 5248, height: 2624)
        #expect(SpherePass.sourceSize(projection: p, fallback: fallback) == CGSize(width: 8192, height: 1344))
        #expect(SpherePass.sourceSize(projection: Look360Defaults.flat, fallback: fallback) == fallback)
        #expect(textureSize(width: 8192, height: 1344, limit: 4096) == TextureSize(width: 4096, height: 672))
    }

    @Test func lensDistortionIsPaddedToFiveCoefficients() {
        var lens = FisheyeLens(u: 0.25, v: 0.5, radius: 0.5, yaw: 0, pitch: 0, roll: 0, halfFov: 100, k: [])
        #expect(SpherePass.distortion(lens) == [0, 0, 0, 0, 0])
        lens.k = [0.1, -0.2, 0.3, 0, 0.5]
        #expect(SpherePass.distortion(lens) == [0.1, -0.2, 0.3, 0, 0.5])
        lens.k = [0.1, 0.2]
        #expect(SpherePass.distortion(lens) == [0.1, 0.2, 0, 0, 0])
    }

    @Test func theLevelRotationIsTheIdentityWhenOffOrMissing() {
        let lens = FisheyeLens(u: 0.25, v: 0.5, radius: 0.5, yaw: 0, pitch: 0, roll: 0, halfFov: 100, k: [])
        let tilt: [Double] = [0, -1, 0, 1, 0, 0, 0, 0, 1]
        var p = SpherePass.Parameters(
            view: ViewState(yaw: 0, pitch: 0, roll: 0, fov: 90), stereo: .mono, coverageH: 360, coverageV: 180,
            lenses: DualFisheye(first: lens, second: lens, level: tilt), pose: tilt, level: true)
        #expect(SpherePass.levelRotation(p) == tilt)
        p.level = false
        #expect(SpherePass.levelRotation(p) == [1, 0, 0, 0, 1, 0, 0, 0, 1])
        p.level = true
        p.lenses = DualFisheye(first: lens, second: lens, level: nil)
        p.pose = nil
        #expect(SpherePass.levelRotation(p) == [1, 0, 0, 0, 1, 0, 0, 0, 1])
    }

    @Test func thePoseOfAPanoramaLevelsAnEquirectangularPictureAndOnlyWhenItIsThere() {
        let tilt: [Double] = [0, -1, 0, 1, 0, 0, 0, 0, 1]
        var p = Look360Defaults.flat
        p.kind = .equirectangular
        #expect(!p.canLevel && p.levelMatrix == nil)
        p.level = tilt
        #expect(p.canLevel && p.levelMatrix == tilt)
        // A pose that is not nine numbers is no pose.
        p.level = [1, 0, 0]
        #expect(!p.canLevel)
        // The pose of a picture means nothing to the other kinds.
        p.level = tilt
        for kind in [ProjectionKind.flat, .cubemap, .mesh, .eac] {
            p.kind = kind
            #expect(!p.canLevel, "\(kind)")
        }
        p.kind = .equirectangular
        let view = ViewState(yaw: 0, pitch: 0, roll: 0, fov: 90)
        #expect(SpherePass.levelRotation(SpherePass.Parameters(view: view, projection: p, level: true)) == tilt)
        #expect(SpherePass.levelRotation(SpherePass.Parameters(view: view, projection: p, level: false)) == [1, 0, 0, 0, 1, 0, 0, 0, 1])
    }

    @Test func theMiddleOfACropIsOnlyUsedForEquirectangularPictures() {
        var p = Look360Defaults.flat
        p.centerH = -40
        p.centerV = 12
        #expect(p.centre.h == 0 && p.centre.v == 0)
        p.kind = .equirectangular
        #expect(p.centre.h == -40 && p.centre.v == 12)
        p.centerH = 400
        p.centerV = -200
        #expect(p.centre.h == 180 && p.centre.v == -90)
        p.centerH = .nan
        #expect(p.centre.h == 0)
        p.kind = .dualFisheye
        #expect(p.centre.h == 0 && p.centre.v == 0)
        // Without a crop the shader gets no offset at all.
        let view = ViewState(yaw: 0, pitch: 0, roll: 0, fov: 90)
        let whole = SpherePass.Parameters(view: view, projection: Look360Defaults.flat, level: true)
        #expect(whole.centerH == 0 && whole.centerV == 0 && whole.pose == nil)
    }
}
