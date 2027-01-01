// The vault key, sealed to this Mac's Secure Enclave and a fingerprint.
//
// The Enclave makes a P-256 key that can only be used after Touch ID, and
// only on this Mac; what leaves it is an opaque blob. We agree a one-time
// key with it (ECDH + HKDF) and encrypt the vault key with that. Opening it
// again needs the Enclave, so it needs the finger: copying the file, or
// reading it as another program, gives nothing.
//
// The access control is `biometryCurrentSet`: adding or removing a
// fingerprint makes the key unusable, and Wardlight falls back to the master
// password. CryptoKit keeps none of this in the keychain, so it works for an
// app without a Developer ID.
//
// Layout: blob length (u16, big-endian), blob, our one-time public key
// (65 bytes, X9.63), ChaChaPoly box, SHA-256 of everything before it. The
// hash only catches damage: CryptoKit stops the whole process when it's given
// a broken Enclave blob.

import CryptoKit
import Foundation
import LocalAuthentication

private let info = Data("wardlight/touchid/v1".utf8)
private let failed = -1, cancelled = -2, changed = -3

private func access(_ gated: Bool) -> SecAccessControl? {
    SecAccessControlCreateWithFlags(
        nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, gated ? [.privateKeyUsage, .biometryCurrentSet] : [.privateKeyUsage], nil)
}

private func derive(_ shared: SharedSecret, _ oneTime: Data) -> SymmetricKey {
    shared.hkdfDerivedSymmetricKey(using: SHA256.self, salt: oneTime, sharedInfo: info, outputByteCount: 32)
}

private func give(_ d: Data, _ out: UnsafeMutablePointer<UInt8>, _ cap: Int) -> Int {
    guard d.count <= cap else { return failed }
    d.copyBytes(to: out, count: d.count)
    return d.count
}

/// 1 when this Mac has a Secure Enclave and an enrolled fingerprint.
@_cdecl("ward_enclave_ready")
public func ready() -> Int32 {
    SecureEnclave.isAvailable && LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil) ? 1 : 0
}

/// Seals `len` bytes. Never prompts. `gated` is 0 only in tests, which can't
/// touch the sensor. Returns the length written, or negative.
@_cdecl("ward_enclave_seal")
public func seal(_ bytes: UnsafePointer<UInt8>, _ len: Int, _ gated: Int32, _ out: UnsafeMutablePointer<UInt8>, _ cap: Int) -> Int {
    guard let ac = access(gated != 0),
        let key = try? SecureEnclave.P256.KeyAgreement.PrivateKey(accessControl: ac)
    else { return failed }
    let once = P256.KeyAgreement.PrivateKey()
    let oncePublic = once.publicKey.x963Representation
    guard let shared = try? once.sharedSecretFromKeyAgreement(with: key.publicKey),
        let box = try? ChaChaPoly.seal(UnsafeRawBufferPointer(start: bytes, count: len), using: derive(shared, oncePublic))
    else { return failed }
    let blob = key.dataRepresentation
    guard blob.count <= Int(UInt16.max) else { return failed }
    var d = Data([UInt8(blob.count >> 8), UInt8(blob.count & 0xff)])
    d.append(blob)
    d.append(oncePublic)
    d.append(box.combined)
    d.append(contentsOf: SHA256.hash(data: d))
    return give(d, out, cap)
}

/// Asks for a fingerprint and opens what `seal` made. Blocks: call it off the
/// main thread. Returns the length, -1 (failed), -2 (cancelled) or -3 (the
/// fingerprints on this Mac changed, or the file is from another Mac or
/// damaged).
@_cdecl("ward_enclave_open")
public func open(
    _ bytes: UnsafePointer<UInt8>, _ len: Int, _ gated: Int32, _ reason: UnsafePointer<CChar>, _ out: UnsafeMutablePointer<UInt8>, _ cap: Int
) -> Int {
    let file = Data(bytes: bytes, count: len)
    guard file.count > 32 + 2 else { return changed }
    let d = file.subdata(in: 0..<(file.count - 32))
    guard Data(SHA256.hash(data: d)) == file.subdata(in: d.count..<file.count) else { return changed }
    let n = Int(d[0]) << 8 | Int(d[1])
    guard d.count > 2 + n + 65 else { return failed }
    let blob = d.subdata(in: 2..<(2 + n))
    let oncePublic = d.subdata(in: (2 + n)..<(2 + n + 65))
    guard let once = try? P256.KeyAgreement.PublicKey(x963Representation: oncePublic),
        let box = try? ChaChaPoly.SealedBox(combined: d.subdata(in: (2 + n + 65)..<d.count)),
        let ac = access(gated != 0)
    else { return failed }

    let context = LAContext()
    // The master password field is right there.
    context.localizedFallbackTitle = ""
    if gated != 0 {
        // Ask first, so that "cancelled" and "no longer valid" are told apart.
        let done = DispatchSemaphore(value: 0)
        var problem: Int?
        context.evaluateAccessControl(ac, operation: .useKeyKeyExchange, localizedReason: String(cString: reason)) { ok, error in
            if !ok {
                switch (error as? LAError)?.code {
                case .userCancel, .systemCancel, .appCancel, .userFallback: problem = cancelled
                default: problem = failed
                }
            }
            done.signal()
        }
        done.wait()
        if let problem { return problem }
    }
    guard let key = try? SecureEnclave.P256.KeyAgreement.PrivateKey(dataRepresentation: blob, authenticationContext: context),
        let shared = try? key.sharedSecretFromKeyAgreement(with: once)
    else { return changed }
    guard let plain = try? ChaChaPoly.open(box, using: derive(shared, oncePublic)) else { return failed }
    return give(plain, out, cap)
}
