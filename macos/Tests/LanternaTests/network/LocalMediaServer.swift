import Foundation
import Network

/// A small HTTP server on 127.0.0.1 that serves the files of a folder, for tests of network playback. It answers
/// `GET` and `Range` requests like a real server, can ask for a user name and password, and remembers what it was
/// asked for (the request lines and whether the user name was sent).
final class LocalMediaServer: @unchecked Sendable {
    private let root: URL
    private let listener: NWListener
    private let queue = DispatchQueue(label: "lanterna.test.http")
    private let lock = NSLock()
    private var served: [String] = []
    /// `user:password` the server demands, `nil` for none.
    var credentials: String?

    private(set) var port: UInt16 = 0

    /// Starts listening on a free port of the loopback address; `nil` when the system does not allow it.
    init?(root: URL) {
        self.root = root
        let parameters = NWParameters.tcp
        guard let listener = try? NWListener(using: parameters) else { return nil }
        self.listener = listener
        let ready = DispatchSemaphore(value: 0)
        listener.stateUpdateHandler = { [weak self] state in
            if case .ready = state { self?.port = listener.port?.rawValue ?? 0 }
            if case .ready = state { ready.signal() }
            if case .failed = state { ready.signal() }
        }
        listener.newConnectionHandler = { [weak self] connection in self?.accept(connection) }
        listener.start(queue: queue)
        guard ready.wait(timeout: .now() + 5) == .success, port != 0 else {
            listener.cancel()
            return nil
        }
    }

    func stop() { listener.cancel() }

    /// The request lines served so far ("GET /clip.mp4"), without the query.
    var requests: [String] { lock.withLock { served } }

    func url(_ path: String, user: String? = nil, query: String? = nil) -> String {
        "http://\(user.map { $0 + "@" } ?? "")127.0.0.1:\(port)/\(path)\(query.map { "?" + $0 } ?? "")"
    }

    // MARK: Connections

    private func accept(_ connection: NWConnection) {
        // Only the loopback address may talk to it.
        if case .hostPort(let host, _) = connection.endpoint, host.debugDescription != "127.0.0.1", !host.debugDescription.contains("::1") {
            connection.cancel()
            return
        }
        connection.start(queue: queue)
        receive(connection, buffer: Data())
    }

    private func receive(_ connection: NWConnection, buffer: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 16 * 1024) { [weak self] data, _, done, error in
            guard let self else { return connection.cancel() }
            var buffer = buffer
            if let data { buffer.append(data) }
            if let end = buffer.range(of: Data("\r\n\r\n".utf8)) {
                let head = String(decoding: buffer[..<end.lowerBound], as: UTF8.self)
                respond(to: head, on: connection)
            } else if error == nil, !done {
                receive(connection, buffer: buffer)
            } else {
                connection.cancel()
            }
        }
    }

    private func respond(to head: String, on connection: NWConnection) {
        let lines = head.components(separatedBy: "\r\n")
        let parts = lines.first?.split(separator: " ") ?? []
        guard parts.count >= 2, parts[0] == "GET" || parts[0] == "HEAD" else { return send(status: "405 Method Not Allowed", body: Data(), on: connection) }
        let target = String(parts[1])
        let path = target.split(separator: "?", maxSplits: 1).first.map(String.init) ?? target
        lock.withLock { served.append("\(parts[0]) \(path)") }
        func header(_ name: String) -> String? {
            lines.dropFirst().first { $0.lowercased().hasPrefix(name.lowercased() + ":") }
                .map { String($0.dropFirst(name.count + 1)).trimmingCharacters(in: .whitespaces) }
        }
        if let credentials {
            let expected = "Basic " + Data(credentials.utf8).base64EncodedString()
            guard header("Authorization") == expected else {
                return send(status: "401 Unauthorized", extra: ["WWW-Authenticate": "Basic realm=\"test\""], body: Data(), on: connection)
            }
        }
        let name = path.removingPercentEncoding.map { String($0.drop { $0 == "/" }) } ?? ""
        let file = root.appendingPathComponent(name)
        guard !name.contains(".."), let data = try? Data(contentsOf: file) else {
            return send(status: "404 Not Found", body: Data(), on: connection)
        }
        let type = switch file.pathExtension {
        case "mp4": "video/mp4"
        case "m3u8": "application/vnd.apple.mpegurl"
        case "ts": "video/mp2t"
        default: "application/octet-stream"
        }
        if let range = header("Range"), range.hasPrefix("bytes="), let spec = range.dropFirst(6).split(separator: "-", omittingEmptySubsequences: false) as [Substring]?,
           spec.count == 2, let start = Int(spec[0]), start < data.count {
            let end = min(Int(spec[1]) ?? data.count - 1, data.count - 1)
            let body = data[start...end]
            return send(
                status: "206 Partial Content",
                extra: ["Content-Type": type, "Content-Range": "bytes \(start)-\(end)/\(data.count)", "Accept-Ranges": "bytes"],
                body: Data(body), on: connection, head: parts[0] == "HEAD")
        }
        send(status: "200 OK", extra: ["Content-Type": type, "Accept-Ranges": "bytes"], body: data, on: connection, head: parts[0] == "HEAD")
    }

    private func send(status: String, extra: [String: String] = [:], body: Data, on connection: NWConnection, head: Bool = false) {
        var text = "HTTP/1.1 \(status)\r\nContent-Length: \(body.count)\r\nConnection: close\r\n"
        for (key, value) in extra { text += "\(key): \(value)\r\n" }
        text += "\r\n"
        var out = Data(text.utf8)
        if !head { out.append(body) }
        connection.send(content: out, completion: .contentProcessed { _ in connection.cancel() })
    }
}
