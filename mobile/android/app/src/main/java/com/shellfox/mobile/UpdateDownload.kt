package com.shellfox.mobile

import java.io.Closeable
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.URL
import java.security.MessageDigest
import javax.net.ssl.HttpsURLConnection

internal interface UpdateResponse : Closeable {
    val status: Int
    val body: InputStream
    fun header(name: String): String?
}

/** One HTTP GET without following redirects. */
internal fun interface UpdateHttp {
    fun get(url: URL, headers: Map<String, String>): UpdateResponse
}

internal object HttpsUpdateHttp : UpdateHttp {
    override fun get(url: URL, headers: Map<String, String>): UpdateResponse {
        val connection = url.openConnection() as HttpsURLConnection
        connection.instanceFollowRedirects = false
        connection.connectTimeout = 15_000
        connection.readTimeout = 30_000
        headers.forEach { (name, value) -> connection.setRequestProperty(name, value) }
        val status = try { connection.responseCode } catch (error: IOException) { connection.disconnect(); throw error }
        return object : UpdateResponse {
            override val status = status
            override val body: InputStream get() = connection.inputStream
            override fun header(name: String): String? = connection.getHeaderField(name)
            override fun close() = connection.disconnect()
        }
    }
}

/** Bytes saved so far in `<apk>.part`, with the server's ETag in `<apk>.etag`. */
internal class UpdatePartial(destination: File, private val size: Long) {
    val part = File(destination.path + ".part")
    private val tag = File(destination.path + ".etag")
    private var digest = MessageDigest.getInstance("SHA-256")
    var received = 0L
        private set
    /** True while the bytes include an earlier attempt's, which may be torn. */
    var resumed = false
        private set

    init {
        storage {
            if (part.length() > size) discard()
            if (part.isFile) part.inputStream().use { input ->
                val buffer = ByteArray(64 * 1024)
                while (true) { val count = input.read(buffer); if (count < 0) break; digest.update(buffer, 0, count); received += count }
            }
        }
        resumed = received > 0
    }

    val etag: String? get() = storage { tag.takeIf { it.isFile }?.readText()?.takeIf { it.isNotEmpty() } }
    fun saveEtag(value: String?) = storage { if (value == null) tag.delete() else tag.writeText(value) }
    fun digest(): String = UpdateFiles.hex(digest.digest())
    fun output(): FileOutputStream = storage { FileOutputStream(part, true) }

    fun write(output: FileOutputStream, buffer: ByteArray, count: Int) {
        received += count
        if (received > size) {
            discard()
            throw UpdateFailure(UpdateFailure.VERIFICATION, "The download is larger than the release.")
        }
        digest.update(buffer, 0, count)
        storage { output.write(buffer, 0, count) }
    }

    fun restart() {
        discard()
        digest = MessageDigest.getInstance("SHA-256")
        received = 0
        resumed = false
    }

    fun discard() { part.delete(); tag.delete() }
}

private inline fun <T> storage(action: () -> T): T =
    try { action() } catch (error: IOException) { throw UpdateFailure.storage(error) }

/**
 * Downloads a release APK, continuing an earlier partial file with an HTTP
 * range. Only a file of the release's size and SHA-256 reaches `destination`.
 */
internal class UpdateDownloader(
    private val http: UpdateHttp,
    private val hosts: Set<String>,
    private val stopped: () -> Boolean,
    private val freeSpace: (File) -> Long = { it.usableSpace },
    private val now: () -> Long = System::nanoTime,
) {
    private enum class Outcome { DONE, RESTART }

    fun download(source: URL, destination: File, size: Long, sha256: String, progress: (Long) -> Unit) {
        var restarts = 0
        while (true) {
            val partial = UpdatePartial(destination, size)
            progress(partial.received)
            if (attempt(source, partial, size, sha256, progress) == Outcome.DONE) {
                storage { if (!partial.part.renameTo(destination)) throw IOException("Cannot move $destination into place") }
                partial.discard()
                return
            }
            partial.restart()
            if (++restarts > 2) throw UpdateFailure(UpdateFailure.DOWNLOAD, "The server did not resume the download.")
        }
    }

    private fun attempt(source: URL, partial: UpdatePartial, size: Long, sha256: String, progress: (Long) -> Unit): Outcome {
        if (partial.received == size) return finish(partial, size, sha256)
        if (freeSpace(partial.part.absoluteFile.parentFile ?: partial.part) < size - partial.received) {
            throw UpdateFailure(UpdateFailure.DISK_FULL, "Not enough storage for the update.")
        }
        open(source, partial).use { response ->
            val length = response.header("Content-Length")?.toLongOrNull()
            when (response.status) {
                // The server ignored the range or the If-Range validator changed.
                200 -> {
                    if (length != null && length != size) {
                        partial.discard()
                        throw UpdateFailure(UpdateFailure.VERIFICATION, "The download size does not match the release.")
                    }
                    if (partial.received > 0) partial.restart()
                }
                206 -> {
                    val saved = partial.etag
                    val etag = response.header("ETag")
                    if (partial.received == 0L ||
                        response.header("Content-Range") != "bytes ${partial.received}-${size - 1}/$size" ||
                        (length != null && length != size - partial.received) ||
                        (saved != null && etag != null && saved != etag)) return Outcome.RESTART
                }
                416 -> return Outcome.RESTART
                else -> throw UpdateFailure(UpdateFailure.DOWNLOAD, "Release download failed with HTTP ${response.status}.")
            }
            partial.saveEtag(response.header("ETag"))
            copy(response, partial, progress)
        }
        return finish(partial, size, sha256)
    }

    private fun open(source: URL, partial: UpdatePartial): UpdateResponse {
        val headers = buildMap {
            put("Accept-Encoding", "identity")
            if (partial.received > 0) {
                put("Range", "bytes=${partial.received}-")
                partial.etag?.takeUnless { it.startsWith("W/") }?.let { put("If-Range", it) }
            }
        }
        var url = source
        repeat(MAX_REDIRECTS + 1) {
            if (url.protocol != "https" || url.port != -1 || url.userInfo != null || url.ref != null || url.host !in hosts) {
                throw UpdateFailure(UpdateFailure.DOWNLOAD, "Untrusted download origin.")
            }
            val response = offline { http.get(url, headers) }
            if (response.status !in REDIRECTS) return response
            val location = response.header("Location")
            response.close()
            url = URL(url, location ?: throw UpdateFailure(UpdateFailure.DOWNLOAD, "Missing redirect location."))
        }
        throw UpdateFailure(UpdateFailure.DOWNLOAD, "Too many download redirects.")
    }

    private fun copy(response: UpdateResponse, partial: UpdatePartial, progress: (Long) -> Unit) {
        val deadline = now() + TIMEOUT_NANOS
        val input = offline { response.body }
        partial.output().use { output ->
            val buffer = ByteArray(64 * 1024)
            while (true) {
                if (stopped()) throw UpdateFailure(UpdateFailure.CANCELLED, "Updater stopped.")
                if (now() > deadline) throw UpdateFailure(UpdateFailure.OFFLINE, "The update download timed out.")
                val count = offline { input.read(buffer) }
                if (count < 0) break
                partial.write(output, buffer, count)
                progress(partial.received)
            }
            storage { output.fd.sync() }
        }
    }

    /** A short file stays for the next attempt. A wrong digest is deleted. */
    private fun finish(partial: UpdatePartial, size: Long, sha256: String): Outcome {
        if (partial.received < size) throw UpdateFailure(UpdateFailure.OFFLINE, "The download ended early.")
        if (partial.digest() == sha256) return Outcome.DONE
        val resumed = partial.resumed
        partial.discard()
        // Bytes from an earlier run may be torn; a fresh download gets one try.
        if (resumed) return Outcome.RESTART
        throw UpdateFailure(UpdateFailure.VERIFICATION, "Release checksum verification failed.")
    }

    private inline fun <T> offline(action: () -> T): T =
        try { action() } catch (error: IOException) { throw UpdateFailure(UpdateFailure.OFFLINE, "The update download stopped.", error) }

    private companion object {
        const val MAX_REDIRECTS = 5
        const val TIMEOUT_NANOS = 30L * 60 * 1_000_000_000
        val REDIRECTS = setOf(301, 302, 303, 307, 308)
    }
}
