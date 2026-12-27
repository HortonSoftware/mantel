package app.mantel.phone

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import java.util.Date
import javax.net.ssl.KeyManager
import javax.net.ssl.KeyManagerFactory
import javax.security.auth.x500.X500Principal

/** Who we are: a key that Android keeps and never gives out, and a certificate for it, signed by itself. */
object Key {
    private const val NAME = "link"
    private const val STORE = "AndroidKeyStore"

    fun get(): Pair<Array<KeyManager>, X509Certificate> {
        val store = KeyStore.getInstance(STORE).apply { load(null) }
        if (!store.containsAlias(NAME)) make()
        val factory = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(store, null) }
        return factory.keyManagers to store.getCertificate(NAME) as X509Certificate
    }
    private fun make() {
        val spec = KeyGenParameterSpec.Builder(NAME, KeyProperties.PURPOSE_SIGN)
            .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
            // TLS hashes by itself and wants only the signature. The certificate is signed with SHA-256.
            .setDigests(KeyProperties.DIGEST_NONE, KeyProperties.DIGEST_SHA256)
            .setCertificateSubject(X500Principal("CN=Mantel"))
            // The clock of the phone may be wrong today. The PC goes by the certificate itself and not by its dates.
            .setCertificateNotBefore(Date(0))
            .setCertificateNotAfter(Date(4_000_000_000_000))
            .build()
        KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, STORE).apply { initialize(spec) }.generateKeyPair()
    }
}
