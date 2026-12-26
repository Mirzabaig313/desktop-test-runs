import Foundation

/// What the installed app and its extension carry after Test Lab signed them again, as
/// `key=value` lines: ids, the signature's team, its entitlements and the provisioning profile.
/// No device id is read out of the profile.
func signingReport() -> [String] {
  let app = Bundle.main
  var lines = ["os=\(ProcessInfo.processInfo.operatingSystemVersionString)"]
  lines += describe(app, as: "app")
  let plugIns = app.builtInPlugInsURL.flatMap {
    try? FileManager.default.contentsOfDirectory(at: $0, includingPropertiesForKeys: nil)
  }
  lines.append("plugins=\(plugIns?.map(\.lastPathComponent).sorted() ?? [])")
  if let widget = plugIns?.first(where: { $0.pathExtension == "appex" })
    .flatMap(Bundle.init(url:))
  {
    lines += describe(widget, as: "ext")
  }
  return lines
}

private func describe(_ bundle: Bundle, as name: String) -> [String] {
  var lines = ["\(name)_bundle_id=\(bundle.bundleIdentifier ?? "none")"]
  if let url = bundle.executableURL, let data = try? Data(contentsOf: url),
    let signature = CodeSignature(executable: data)
  {
    lines.append("\(name)_signed_as=\(signature.identifier)")
    lines.append("\(name)_team=\(signature.team ?? "none")")
    lines.append("\(name)_adhoc=\(signature.isAdHoc)")
    lines.append("\(name)_entitlements=\(signature.entitlements)")
  } else {
    lines.append("\(name)_signature=unread")
  }
  let profile = bundle.bundleURL.appendingPathComponent("embedded.mobileprovision")
  lines.append("\(name)_profile=\(profileSummary(profile))")
  return lines
}

/// The property list inside the profile's signed envelope, reduced to what the probe asks.
private func profileSummary(_ url: URL) -> String {
  guard let data = try? Data(contentsOf: url) else { return "none" }
  guard let start = data.range(of: Data("<?xml".utf8)),
    let end = data.range(of: Data("</plist>".utf8)), start.lowerBound < end.upperBound,
    let plist = try? PropertyListSerialization.propertyList(
      from: data[start.lowerBound..<end.upperBound], format: nil) as? [String: Any]
  else { return "unread" }
  let entitlements = plist["Entitlements"] as? [String: Any]
  let devices = (plist["ProvisionedDevices"] as? [String])?.count ?? 0
  let everyDevice = plist["ProvisionsAllDevices"] as? Bool ?? false
  let id = entitlements?["application-identifier"] as? String ?? "none"
  return "id \(id) devices \(devices) all \(everyDevice)"
}

/// The parts the probe asks of the signature in a thin 64-bit Mach-O file.
private struct CodeSignature {
  private(set) var identifier = ""
  private(set) var team: String?
  private(set) var isAdHoc = false
  private(set) var entitlements = "none"

  init?(executable data: Data) {
    guard let blob = Self.signatureBlob(in: data),
      let count = blob.bigEndian(at: 8), count < 64
    else { return nil }
    for index in 0..<Int(count) {
      guard let type = blob.bigEndian(at: 12 + index * 8),
        let offset = blob.bigEndian(at: 16 + index * 8), Int(offset) < blob.count
      else { return nil }
      let slot = blob.dropFirst(Int(offset))
      switch type {
      case 0: readCodeDirectory(Data(slot))
      case 5: readEntitlements(Data(slot))
      default: break
      }
    }
  }

  /// Finds LC_CODE_SIGNATURE (0x1d) among the load commands.
  private static func signatureBlob(in data: Data) -> Data? {
    guard data.littleEndian(at: 0) == 0xfeed_facf, let commands = data.littleEndian(at: 16) else {
      return nil
    }
    var at = 32
    for _ in 0..<commands {
      guard let command = data.littleEndian(at: at), let size = data.littleEndian(at: at + 4),
        size >= 8
      else { return nil }
      if command == 0x1d, let offset = data.littleEndian(at: at + 8), Int(offset) < data.count {
        return Data(data.dropFirst(Int(offset)))
      }
      at += Int(size)
    }
    return nil
  }

  private mutating func readCodeDirectory(_ slot: Data) {
    guard let version = slot.bigEndian(at: 8), let flags = slot.bigEndian(at: 12),
      let name = slot.bigEndian(at: 20)
    else { return }
    isAdHoc = flags & 0x2 != 0
    identifier = slot.text(at: Int(name)) ?? ""
    if version >= 0x20200, let offset = slot.bigEndian(at: 48), offset != 0 {
      team = slot.text(at: Int(offset))
    }
  }

  private mutating func readEntitlements(_ slot: Data) {
    guard let length = slot.bigEndian(at: 4), length > 8, Int(length) <= slot.count,
      let plist = try? PropertyListSerialization.propertyList(
        from: slot[8..<Int(length)], format: nil) as? [String: Any]
    else { return }
    entitlements = plist.keys.sorted().map { "\($0):\(plist[$0].map { "\($0)" } ?? "")" }
      .joined(separator: " ").replacingOccurrences(of: "\n", with: " ")
  }
}

/// Reads of a `Data` that starts at index 0; `nil` past its end.
extension Data {
  fileprivate func bigEndian(at offset: Int) -> UInt32? {
    guard offset >= 0, offset + 4 <= count else { return nil }
    return self[offset..<offset + 4].reduce(0) { $0 << 8 | UInt32($1) }
  }

  fileprivate func littleEndian(at offset: Int) -> UInt32? {
    bigEndian(at: offset)?.byteSwapped
  }

  fileprivate func text(at offset: Int) -> String? {
    guard offset < count else { return nil }
    return String(data: self[offset...].prefix { $0 != 0 }, encoding: .utf8)
  }
}
