package dev.xrack.platform

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.io.FileOutputStream
import java.io.IOException
import java.nio.channels.FileChannel
import java.nio.file.Files
import java.nio.file.NoSuchFileException
import java.nio.file.Path
import java.nio.file.StandardCopyOption
import java.nio.file.StandardOpenOption
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

internal object XRackCredentials {
    const val READ = 0
    const val WRITE = 1
    const val REMOVE = 2

    private const val STORE = "AndroidKeyStore"
    private const val KEY_ALIAS = "dev.xrack.credentials.v1"
    private const val VERSION = 1
    private const val NONCE_SIZE = 12
    private const val TAG_SIZE = 16

    @Synchronized
    fun access(context: Context, operation: Int, name: String, value: ByteArray?): ByteArray? {
        val identity = name.toByteArray(Charsets.UTF_8)
        try {
            val directory = context.noBackupFilesDir.toPath().resolve("xrack-credentials")
            Files.createDirectories(directory)
            val digest = MessageDigest.getInstance("SHA-256").digest(identity)
            val record = directory.resolve(Base64.encodeToString(
                digest, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING,
            ))
            // The JVM monitor prevents overlapping locks, and the file lock covers other app processes.
            FileChannel.open(directory.resolve(".lock"), StandardOpenOption.CREATE, StandardOpenOption.WRITE)
                .use { channel ->
                    channel.lock().use {
                        val temporary = directory.resolve(".pending")
                        Files.deleteIfExists(temporary)
                        return when (operation) {
                            READ -> read(record, identity)
                            WRITE -> {
                                write(record, temporary, identity, requireNotNull(value))
                                null
                            }
                            REMOVE -> {
                                Files.deleteIfExists(record)
                                null
                            }
                            else -> throw IllegalArgumentException("Unknown credential operation.")
                        }
                    }
                }
        } catch (error: IOException) {
            throw storageError(error)
        } catch (error: GeneralSecurityException) {
            throw storageError(error)
        }
    }

    private fun storageError(error: Exception) =
        IllegalStateException("Android credential storage failed (${error.javaClass.simpleName}).", error)

    private fun key(create: Boolean): SecretKey {
        val store = KeyStore.getInstance(STORE)
        store.load(null)
        val existing = store.getKey(KEY_ALIAS, null)
        if (existing is SecretKey) return existing
        if (existing != null || !create) {
            throw GeneralSecurityException("The Android credential key is unavailable.")
        }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).run {
            init(KeyGenParameterSpec.Builder(
                KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            ).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build())
            generateKey()
        }
    }

    private fun read(record: Path, identity: ByteArray): ByteArray? {
        val contents = try { Files.readAllBytes(record) } catch (_: NoSuchFileException) { return null }
        val ciphertext = 1 + NONCE_SIZE
        if (contents.size < ciphertext + TAG_SIZE || contents[0].toInt() != VERSION) {
            throw IOException("Unrecognized credential record.")
        }
        return Cipher.getInstance("AES/GCM/NoPadding").run {
            init(Cipher.DECRYPT_MODE, key(false), GCMParameterSpec(TAG_SIZE * 8, contents, 1, NONCE_SIZE))
            updateAAD(identity)
            doFinal(contents, ciphertext, contents.size - ciphertext)
        }
    }

    private fun write(record: Path, temporary: Path, identity: ByteArray, value: ByteArray) {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key(true))
        cipher.updateAAD(identity)
        val ciphertext = cipher.doFinal(value)
        val nonce = cipher.iv
        if (nonce.size != NONCE_SIZE) throw GeneralSecurityException("Unexpected credential nonce size.")
        try {
            FileOutputStream(temporary.toFile()).use { output ->
                output.write(VERSION)
                output.write(nonce)
                output.write(ciphertext)
                output.fd.sync()
            }
            Files.move(temporary, record, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } finally {
            Files.deleteIfExists(temporary)
        }
    }
}
