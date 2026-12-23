import Foundation
import LanternaCore

/// The rows of the picture information panel: one for each row the core read, in the core's order, labelled here.
/// Port of `windows/src/panels/image_info/rows.rs`. The rows are read only and use the same row model as the
/// Statistics, so a long value (a file name, a lens) is cut with an ellipsis on screen while the full text goes to
/// VoiceOver as the value of the row.
enum ImageInfoRows {
    static func make(_ core: [InfoRow]) -> [SettingsRow] {
        core.map { row in
            let (id, label) = names(row.field)
            let value: String
            switch row.value {
            case .text(let text): value = text
            // A location is a yes in the words of the app, never a coordinate.
            case .present: value = Strings.text(.imageInfoLocationPresent)
            }
            return SettingsRow(id: id, label: Strings.text(label), hint: nil, control: .info(value: value))
        }
    }

    private static func names(_ field: InfoField) -> (SettingsRowID, Key) {
        switch field {
        case .fileName: (.imageInfoName, .imageInfoName)
        case .format: (.imageInfoFormat, .imageInfoFormat)
        case .size: (.imageInfoSize, .imageInfoSize)
        case .fileSize: (.imageInfoFileSize, .imageInfoFileSize)
        case .frames: (.imageInfoFrames, .imageInfoFrames)
        case .taken: (.imageInfoTaken, .imageInfoTaken)
        case .camera: (.imageInfoCamera, .imageInfoCamera)
        case .lens: (.imageInfoLens, .imageInfoLens)
        case .exposure: (.imageInfoExposure, .imageInfoExposure)
        case .focal: (.imageInfoFocal, .imageInfoFocal)
        case .location: (.imageInfoLocation, .imageInfoLocation)
        case .triangles: (.imageInfoTriangles, .infoModelTriangles)
        case .vertices: (.imageInfoVertices, .infoModelVertices)
        case .parts: (.imageInfoParts, .infoModelParts)
        case .textures: (.imageInfoTextures, .infoModelTextures)
        case .missingFiles: (.imageInfoMissing, .infoModelMissing)
        }
    }
}
