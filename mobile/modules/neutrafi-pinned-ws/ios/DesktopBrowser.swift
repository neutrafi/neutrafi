import ExpoModulesCore
import Network

/**
 * One mDNS browse for `_neutrafi._tcp` (protocol §3). The TXT record comes from
 * the browse result; each host and port comes from a plain TCP connection that
 * is cancelled as soon as it is ready. Results are reported at the timeout.
 */
final class DesktopBrowser {
  private let queue = DispatchQueue(label: "neutrafi.desktop-browse")
  private var browser: NWBrowser?
  private var connections: [String: NWConnection] = [:]
  private var found: [[String: Any]] = []
  private var promise: Promise?

  func browse(timeoutMs: Int, promise: Promise) {
    self.promise = promise
    let browser = NWBrowser(
      for: .bonjourWithTXTRecord(type: "_neutrafi._tcp", domain: nil),
      using: NWParameters()
    )
    self.browser = browser
    browser.stateUpdateHandler = { state in
      switch state {
      case .waiting(let error), .failed(let error):
        // kDNSServiceErr_PolicyDenied: Local Network access is off for this app.
        if case .dns(let code) = error, code == -65570 {
          self.finish(denied: true)
        }
      default:
        break
      }
    }
    browser.browseResultsChangedHandler = { results, _ in
      for result in results {
        self.resolve(result)
      }
    }
    browser.start(queue: queue)
    queue.asyncAfter(deadline: .now() + .milliseconds(timeoutMs)) {
      self.finish(denied: false)
    }
  }

  private func resolve(_ result: NWBrowser.Result) {
    // A result that arrives after the timeout is ignored.
    guard promise != nil, case .service(let name, _, _, _) = result.endpoint,
          connections[name] == nil else {
      return
    }
    var txt: [String: String] = [:]
    if case .bonjour(let record) = result.metadata {
      txt = record.dictionary
    }
    let connection = NWConnection(to: result.endpoint, using: .tcp)
    connection.stateUpdateHandler = { state in
      switch state {
      case .ready:
        if case .hostPort(let host, let port)? = connection.currentPath?.remoteEndpoint {
          self.found.append([
            "name": name,
            "host": "\(host)",
            "port": Int(port.rawValue),
            "txt": txt,
          ])
        }
        connection.cancel()
      case .failed:
        connection.cancel()
      default:
        break
      }
    }
    connections[name] = connection
    connection.start(queue: queue)
  }

  /** Runs on `queue`; the first call settles the promise, later calls do nothing. */
  private func finish(denied: Bool) {
    guard let promise else { return }
    self.promise = nil
    browser?.cancel()
    browser = nil
    connections.values.forEach { $0.cancel() }
    connections.removeAll()
    if denied {
      promise.reject("local_network_denied", "Local Network access is off for Neutrafi Remote.")
    } else {
      promise.resolve(found)
    }
  }
}
