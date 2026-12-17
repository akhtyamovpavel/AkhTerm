package org.akhterm.mobile.data.storage

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.encodeToString
import org.akhterm.mobile.data.model.PairedCredentials
import org.akhterm.mobile.data.model.RemoteJson
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Encrypts paired credentials and multi-desktop host profiles using
 * Android Keystore AES-256-GCM with per-write random 96-bit IVs.
 */
class SecureTokenStore(
    context: Context,
) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    @Synchronized
    fun load(): PairedCredentials? {
        val encoded = prefs.getString(KEY_PAYLOAD, null) ?: return null
        val plaintext = decryptString(encoded) ?: run {
            clear()
            return null
        }
        return runCatching {
            RemoteJson.decodeFromString(PairedCredentials.serializer(), plaintext)
        }.getOrElse {
            clear()
            null
        }
    }

    @Synchronized
    fun save(credentials: PairedCredentials) {
        prefs.edit().putString(KEY_PAYLOAD, encryptString(RemoteJson.encodeToString(credentials))).apply()
    }

    @Synchronized
    fun clear() {
        prefs.edit().remove(KEY_PAYLOAD).remove(KEY_PROFILES).apply()
        deleteKeystoreAlias()
    }

    @Synchronized
    fun loadProfiles(): List<PairedCredentials> {
        val encoded = prefs.getString(KEY_PROFILES, null)
        if (encoded == null) {
            return listOfNotNull(load())
        }
        val plaintext = decryptString(encoded) ?: run {
            prefs.edit().remove(KEY_PROFILES).apply()
            return emptyList()
        }
        return runCatching {
            RemoteJson.decodeFromString(ListSerializer(PairedCredentials.serializer()), plaintext)
        }.getOrElse {
            prefs.edit().remove(KEY_PROFILES).apply()
            emptyList()
        }
    }

    @Synchronized
    fun saveProfile(credentials: PairedCredentials) {
        val updated = loadProfiles()
            .filterNot { it.deviceId == credentials.deviceId || it.baseUrl == credentials.baseUrl }
            .toMutableList()
        updated.add(0, credentials)
        persistProfiles(updated)
        save(credentials)
    }

    @Synchronized
    fun selectProfile(deviceId: String): PairedCredentials? {
        val chosen = loadProfiles().firstOrNull { it.deviceId == deviceId } ?: return null
        save(chosen)
        return chosen
    }

    @Synchronized
    fun removeProfile(deviceId: String): PairedCredentials? {
        val remaining = loadProfiles().filterNot { it.deviceId == deviceId }
        if (remaining.isEmpty()) {
            clear()
            return null
        }
        persistProfiles(remaining)
        val active = load()
        return if (active == null || active.deviceId == deviceId) {
            val next = remaining.first()
            save(next)
            next
        } else {
            active
        }
    }

    private fun persistProfiles(list: List<PairedCredentials>) {
        val json = RemoteJson.encodeToString(ListSerializer(PairedCredentials.serializer()), list)
        prefs.edit().putString(KEY_PROFILES, encryptString(json)).apply()
    }

    private fun encryptString(plaintext: String): String {
        return try {
            encryptWithCurrentKey(plaintext)
        } catch (_: Exception) {
            deleteKeystoreAlias()
            encryptWithCurrentKey(plaintext)
        }
    }

    private fun encryptWithCurrentKey(plaintext: String): String {
        val bytes = plaintext.toByteArray(Charsets.UTF_8)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateSecretKey())
        val iv = cipher.iv
        val ciphertext = cipher.doFinal(bytes)
        val combined = ByteArray(iv.size + ciphertext.size)
        System.arraycopy(iv, 0, combined, 0, iv.size)
        System.arraycopy(ciphertext, 0, combined, iv.size, ciphertext.size)
        return Base64.encodeToString(combined, Base64.NO_WRAP)
    }

    private fun deleteKeystoreAlias() {
        runCatching {
            val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
            if (keyStore.containsAlias(KEY_ALIAS)) {
                keyStore.deleteEntry(KEY_ALIAS)
            }
        }
    }

    private fun decryptString(encoded: String): String? {
        return try {
            val blob = Base64.decode(encoded, Base64.NO_WRAP)
            if (blob.size <= GCM_IV_LENGTH) return null
            val iv = blob.copyOfRange(0, GCM_IV_LENGTH)
            val ciphertext = blob.copyOfRange(GCM_IV_LENGTH, blob.size)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateSecretKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
            cipher.doFinal(ciphertext).toString(Charsets.UTF_8)
        } catch (_: Exception) {
            null
        }
    }

    private fun getOrCreateSecretKey(): SecretKey {
        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (keyStore.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }

        val keyGenerator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        keyGenerator.init(spec)
        return keyGenerator.generateKey()
    }

    companion object {
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val KEY_ALIAS = "akhterm_mobile_credentials_v1"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val GCM_IV_LENGTH = 12
        private const val GCM_TAG_BITS = 128
        private const val PREFS_NAME = "akhterm_secure_store"
        private const val KEY_PAYLOAD = "paired_credentials_gcm"
        private const val KEY_PROFILES = "paired_profiles_gcm"
    }
}
