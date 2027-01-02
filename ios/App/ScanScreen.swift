import AVFoundation
import BoardCore
import SwiftUI

/// The first thing to see, and again if the board has a new code.
struct ScanScreen: View {
    var canCancel = false
    @Environment(Model.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var access = AVCaptureDevice.authorizationStatus(for: .video)
    @State private var isWrong = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if canCancel { Button("Cancel") { dismiss() }.frame(minHeight: 44) }
            Text("Point at the code on the board").font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
            Text("On the Kindle, open Settings and tap Add a phone, or Phones if there is one already.").foregroundStyle(.white.opacity(0.8))
            finder.aspectRatio(1, contentMode: .fit).frame(maxWidth: .infinity).padding(.vertical, 14)
            Text(
                isWrong
                    ? "That's another code. The right one is on the board, under Settings."
                    : "That's all the setup. Everyone at home scans the same code and shares the same board."
            )
            .foregroundStyle(.white.opacity(0.8))
            Spacer(minLength: 0)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(.white)
        .background(Color.ink.ignoresSafeArea())
        .tint(.white)
        .preferredColorScheme(.dark)
        .task {
            if access == .notDetermined {
                _ = await AVCaptureDevice.requestAccess(for: .video)
                access = AVCaptureDevice.authorizationStatus(for: .video)
            }
        }
    }

    @ViewBuilder private var finder: some View {
        ZStack {
            Color(white: 0.35)
            if access == .authorized {
                Camera { text in
                    guard let pairing = Pairing(link: text) else {
                        isWrong = true
                        return
                    }
                    UINotificationFeedbackGenerator().notificationOccurred(.success)
                    model.connect(pairing)
                    if canCancel { dismiss() }
                }
                .accessibilityLabel("Camera")
            } else if access == .denied || access == .restricted {
                VStack(spacing: 14) {
                    Text("Scanning needs the camera.")
                    Button("Open Settings") { openURL(URL(string: UIApplication.openSettingsURLString)!) }
                        .padding(.horizontal, 18).frame(minHeight: 44)
                        .background(.white, in: .capsule).foregroundStyle(Color.ink)
                }
                .font(.headline)
            }
        }
        .clipShape(.rect(cornerRadius: 24))
        .overlay {
            Image(systemName: "viewfinder").resizable().fontWeight(.ultraLight).padding(28)
                .allowsHitTesting(false).accessibilityHidden(true)
                .opacity(access == .authorized ? 1 : 0)
        }
    }
}

/// What the camera sees, and each new QR code in it.
private struct Camera: UIViewRepresentable {
    var onCode: (String) -> Void

    func makeCoordinator() -> Scanner { Scanner() }

    func makeUIView(context: Context) -> Preview {
        let view = Preview()
        view.preview.session = context.coordinator.session
        view.preview.videoGravity = .resizeAspectFill
        context.coordinator.onCode = onCode
        context.coordinator.start()
        return view
    }

    func updateUIView(_ view: Preview, context: Context) { context.coordinator.onCode = onCode }

    static func dismantleUIView(_ view: Preview, coordinator: Scanner) { coordinator.stop() }

    final class Preview: UIView {
        override static var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
        var preview: AVCaptureVideoPreviewLayer { layer as! AVCaptureVideoPreviewLayer }
    }

    final class Scanner: NSObject, AVCaptureMetadataOutputObjectsDelegate {
        let session = AVCaptureSession()
        var onCode: (String) -> Void = { _ in }
        private var last: String?
        /// Starting the camera takes a while.
        private let queue = DispatchQueue(label: "camera")

        func start() {
            guard let camera = AVCaptureDevice.default(for: .video),
                let input = try? AVCaptureDeviceInput(device: camera), session.canAddInput(input)
            else { return }
            session.addInput(input)
            let output = AVCaptureMetadataOutput()
            guard session.canAddOutput(output) else { return }
            session.addOutput(output)
            output.setMetadataObjectsDelegate(self, queue: .main)
            output.metadataObjectTypes = [.qr]
            queue.async { [session] in session.startRunning() }
        }

        func stop() {
            queue.async { [session] in session.stopRunning() }
        }

        func metadataOutput(
            _ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection
        ) {
            guard let code = (objects.first as? AVMetadataMachineReadableCodeObject)?.stringValue, code != last
            else { return }
            last = code
            onCode(code)
        }
    }
}
