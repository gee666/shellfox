package com.shellfox.mobile

import java.io.File
import java.io.IOException
import java.security.MessageDigest

/** A failure with a code the JS layer turns into a specific message. */
internal class UpdateFailure(val code: String, message: String, cause: Throwable? = null) : Exception(message, cause) {
    companion object {
        const val OFFLINE = "OFFLINE"
        const val DISK_FULL = "DISK_FULL"
        const val STORAGE = "STORAGE"
        const val VERIFICATION = "VERIFICATION"
        const val DOWNLOAD = "DOWNLOAD"
        const val CANCELLED = "CANCELLED"

        /** Classifies a failed write to the update directory. */
        fun storage(error: IOException): UpdateFailure =
            if (generateSequence<Throwable>(error) { it.cause }.any { cause ->
                    cause.message?.let { "ENOSPC" in it || "No space left" in it } == true
                }) UpdateFailure(DISK_FULL, "Not enough storage for the update.", error)
            else UpdateFailure(STORAGE, "Cannot save the update.", error)
    }
}

/**
 * Update files live in `<root>/<version>-<digest prefix>/<apk>`, so a partial
 * file is only ever continued with the same release bytes.
 */
internal object UpdateFiles {
    private val SLOT = Regex("((?:0|[1-9][0-9]*)\\.(?:0|[1-9][0-9]*)\\.(?:0|[1-9][0-9]*))-[0-9a-f]{16}")

    /** Returns the APK path for a release and removes every other download. */
    fun slot(root: File, version: String, sha256: String): File {
        val id = "$version-${sha256.take(16)}"
        require(SLOT.matches(id)) { "Invalid release asset." }
        root.listFiles()?.filter { it.name != id }?.forEach { it.deleteRecursively() }
        val directory = File(root, id)
        if (!directory.isDirectory && !directory.mkdirs()) throw UpdateFailure.storage(IOException("Cannot create $directory"))
        return File(directory, "shellfox-mobile-$version-android.apk")
    }

    /** Removes downloads that are not newer than the installed version, such as one just installed. */
    fun prune(root: File, installed: String) {
        root.listFiles()?.forEach { entry ->
            val version = SLOT.matchEntire(entry.name)?.groupValues?.get(1)
            if (!entry.isDirectory || version == null || !isNewer(version, installed)) entry.deleteRecursively()
        }
    }

    /** Mirrors `isNewerVersion` in mobile/src/updates/releases.ts. */
    fun isNewer(candidate: String, current: String): Boolean {
        val core = TEST_BUILD.matchEntire(current)?.groupValues?.get(1)
        val next = components(candidate) ?: return false
        val installed = components(core ?: current) ?: return false
        for (i in 0..2) if (next[i] != installed[i]) return next[i] > installed[i]
        return core != null
    }

    fun matches(file: File, size: Long, sha256: String): Boolean =
        file.isFile && file.length() == size && sha256(file) == sha256

    fun sha256(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buffer = ByteArray(64 * 1024)
            while (true) { val count = input.read(buffer); if (count < 0) break; digest.update(buffer, 0, count) }
        }
        return hex(digest.digest())
    }

    fun hex(bytes: ByteArray) = bytes.joinToString("") { "%02x".format(it.toInt() and 255) }

    private val TEST_BUILD = Regex("(.+)-(?:alpha|beta|rc)\\.[1-9][0-9]?")
    private fun components(version: String): List<Long>? =
        version.split('.').takeIf { it.size == 3 && it.all { part -> part.matches(Regex("0|[1-9][0-9]{0,17}")) } }
            ?.map { it.toLong() }
}
