package com.shellfox.mobile

import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.URL
import java.security.MessageDigest
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class UpdateDownloadTest {
    @get:Rule val temp = TemporaryFolder()

    private val release = ByteArray(300_000) { (it * 31 % 251).toByte() }
    private val sha = UpdateFiles.hex(MessageDigest.getInstance("SHA-256").digest(release))
    private val source = URL("https://github.com/gee666/shellfox/releases/download/v0.9.0/shellfox-mobile-0.9.0-android.apk")
    private val asset = URL("https://release-assets.githubusercontent.com/asset")

    /** Redirects github.com to the asset host and serves [bytes] there. */
    private inner class Server(var bytes: ByteArray = release) : UpdateHttp {
        val requests = mutableListOf<Pair<URL, Map<String, String>>>()
        var honorRange = true
        var etag: String? = "\"one\""
        var failAfter: Int? = null
        var status: Int? = null

        override fun get(url: URL, headers: Map<String, String>): UpdateResponse {
            requests += url to headers
            if (url.host == "github.com") return response(302, mapOf("Location" to asset.toString()), ByteArray(0))
            status?.let { return response(it, emptyMap(), ByteArray(0)) }
            val start = headers["Range"]?.removePrefix("bytes=")?.removeSuffix("-")?.toInt()
            val unchanged = headers["If-Range"]?.let { it == etag } ?: true
            val tags = etag?.let { mapOf("ETag" to it) } ?: emptyMap()
            if (start == null || !honorRange || !unchanged) {
                return response(200, tags + ("Content-Length" to "${bytes.size}"), bytes)
            }
            if (start >= bytes.size) return response(416, emptyMap(), ByteArray(0))
            val body = bytes.copyOfRange(start, bytes.size)
            return response(206, tags + mapOf("Content-Length" to "${body.size}",
                "Content-Range" to "bytes $start-${bytes.size - 1}/${bytes.size}"), body)
        }

        private fun response(status: Int, headers: Map<String, String>, body: ByteArray) = object : UpdateResponse {
            override val status = status
            override val body: InputStream = failAfter?.takeIf { status == 200 || status == 206 }
                ?.let { limit -> failFromThis(body, limit).also { failAfter = null } } ?: ByteArrayInputStream(body)
            override fun header(name: String) = headers[name]
            override fun close() {}
        }

        private fun failFromThis(body: ByteArray, limit: Int) = object : InputStream() {
            var position = 0
            override fun read(): Int = throw UnsupportedOperationException()
            override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
                if (position >= limit) throw IOException("Connection reset")
                val count = minOf(length, limit - position, body.size - position)
                if (count <= 0) return -1
                System.arraycopy(body, position, buffer, offset, count)
                position += count
                return count
            }
        }
    }

    private val hosts = setOf("github.com", "release-assets.githubusercontent.com")
    private fun destination() = UpdateFiles.slot(temp.root, "0.9.0", sha)
    private fun downloader(server: UpdateHttp, free: Long = Long.MAX_VALUE) =
        UpdateDownloader(server, hosts, { false }, { free })
    private fun failure(action: () -> Unit): UpdateFailure =
        try { action(); throw AssertionError("expected a failure") } catch (error: UpdateFailure) { error }
    private fun UpdateDownloader.run(file: File, size: Long = release.size.toLong(), digest: String = sha) =
        download(source, file, size, digest) {}

    @Test fun resumesAfterNetworkLossWithRangeAndIfRange() {
        val server = Server().apply { failAfter = 100_000 }
        val file = destination()
        assertEquals(UpdateFailure.OFFLINE, failure { downloader(server).run(file) }.code)
        assertFalse(file.exists())
        assertEquals(100_000L, File(file.path + ".part").length())
        // A new downloader is what a restarted app uses.
        downloader(server).run(file)
        assertArrayEquals(release, file.readBytes())
        val resumed = server.requests.last().second
        assertEquals("bytes=100000-", resumed["Range"]); assertEquals("\"one\"", resumed["If-Range"])
        assertFalse(File(file.path + ".part").exists()); assertFalse(File(file.path + ".etag").exists())
    }

    @Test fun followsRedirectsAndRejectsUntrustedHosts() {
        val file = destination()
        val server = Server()
        downloader(server).run(file)
        assertEquals(listOf("github.com", "release-assets.githubusercontent.com"), server.requests.map { it.first.host })
        val evil = UpdateHttp { _, _ -> object : UpdateResponse {
            override val status = 302
            override val body: InputStream = ByteArrayInputStream(ByteArray(0))
            override fun header(name: String) = if (name == "Location") "https://example.com/apk" else null
            override fun close() {}
        } }
        file.delete()
        assertEquals("Untrusted download origin.", failure { downloader(evil).run(file) }.message)
    }

    @Test fun restartsFromZeroWhenTheServerIgnoresTheRange() {
        val server = Server().apply { failAfter = 50_000 }
        val file = destination()
        failure { downloader(server).run(file) }
        server.honorRange = false
        downloader(server).run(file)
        assertArrayEquals(release, file.readBytes())
    }

    @Test fun restartsWhenTheEtagChanges() {
        val server = Server().apply { failAfter = 50_000 }
        val file = destination()
        failure { downloader(server).run(file) }
        server.etag = "\"two\""
        downloader(server).run(file)
        assertArrayEquals(release, file.readBytes())
        assertEquals("\"one\"", server.requests.last().second["If-Range"])

        // A weak ETag cannot be sent as If-Range, so a changed one in a 206 restarts.
        val weak = Server().apply { etag = "W/\"one\""; failAfter = 50_000 }
        val other = File(temp.root, "weak.apk")
        failure { downloader(weak).run(other) }
        weak.etag = "W/\"two\""
        downloader(weak).run(other)
        assertArrayEquals(release, other.readBytes())
        assertNull(weak.requests[weak.requests.size - 3].second["If-Range"])
        assertNull(weak.requests.last().second["Range"])
    }

    @Test fun restartsWhenTheResumedLengthDoesNotMatch() {
        val file = destination()
        File(file.path + ".part").writeBytes(release.copyOf(1_000))
        val wrong = object : UpdateHttp {
            var calls = 0
            val inner = Server()
            override fun get(url: URL, headers: Map<String, String>): UpdateResponse {
                val response = inner.get(url, headers)
                if (response.status != 206 || calls++ > 0) return response
                return object : UpdateResponse by response {
                    override fun header(name: String) = if (name == "Content-Length") "1" else response.header(name)
                }
            }
        }
        downloader(wrong).run(file)
        assertArrayEquals(release, file.readBytes())
        assertNull(wrong.inner.requests.last().second["Range"])
    }

    @Test fun restartsAfter416() {
        val server = Server()
        val file = destination()
        File(file.path + ".part").writeBytes(release.copyOf(1_000))
        var refused = false
        val once = UpdateHttp { url, headers ->
            server.status = if (url.host != "github.com" && !refused) 416.also { refused = true } else null
            server.get(url, headers)
        }
        downloader(once).run(file)
        assertArrayEquals(release, file.readBytes())
        assertEquals("bytes=1000-", server.requests[1].second["Range"])
        assertNull(server.requests.last().second["Range"])
    }

    @Test fun dropsAnOversizedPartialFileBeforeRequesting() {
        val server = Server()
        val file = destination()
        File(file.path + ".part").writeBytes(release + release)
        downloader(server).run(file)
        assertArrayEquals(release, file.readBytes())
        assertNull(server.requests.last().second["Range"])
    }

    @Test fun discardsATornPartialFileAndDownloadsFresh() {
        val file = destination()
        val torn = release.copyOf().also { it[10] = (it[10] + 1).toByte() }
        File(file.path + ".part").writeBytes(torn)
        val server = Server()
        downloader(server).run(file)
        assertArrayEquals(release, file.readBytes())
        assertEquals(2, server.requests.size)
    }

    @Test fun failsVerificationAndDeletesBadBytes() {
        val file = destination()
        val server = Server(release.copyOf().also { it[0] = (it[0] + 1).toByte() })
        assertEquals(UpdateFailure.VERIFICATION, failure { downloader(server).run(file) }.code)
        assertFalse(file.exists()); assertFalse(File(file.path + ".part").exists())
        val long = Server(release + byteArrayOf(1))
        assertEquals(UpdateFailure.VERIFICATION, failure { downloader(long).run(file) }.code)
        assertFalse(File(file.path + ".part").exists())
    }

    @Test fun reportsDiskFullBeforeDownloading() {
        val server = Server()
        assertEquals(UpdateFailure.DISK_FULL, failure { downloader(server, free = 10).run(destination()) }.code)
        assertTrue(server.requests.isEmpty())
        val enospc = IOException("write failed: ENOSPC (No space left on device)")
        assertEquals(UpdateFailure.DISK_FULL, UpdateFailure.storage(IOException("x", enospc)).code)
        assertEquals(UpdateFailure.STORAGE, UpdateFailure.storage(IOException("EACCES")).code)
    }

    @Test fun reportsHttpFailuresAndCancellation() {
        val server = Server().apply { status = 404 }
        assertEquals(UpdateFailure.DOWNLOAD, failure { downloader(server).run(destination()) }.code)
        val stopped = UpdateDownloader(Server(), hosts, { true }, { Long.MAX_VALUE })
        assertEquals(UpdateFailure.CANCELLED, failure { stopped.run(destination()) }.code)
    }

    @Test fun keepsOnlyTheCurrentReleaseSlot() {
        val old = UpdateFiles.slot(temp.root, "0.8.0", "cd".repeat(32)).apply { writeText("old") }
        File(temp.root, "shellfox-legacy.apk").writeText("legacy")
        val current = destination()
        assertFalse(old.exists()); assertEquals(listOf(current.parentFile!!.name), temp.root.list()!!.toList())
        assertNotEquals(destination(), UpdateFiles.slot(temp.root, "0.9.0", "ef".repeat(32)))
        assertEquals(1, temp.root.list()!!.size)
    }

    @Test fun prunesDownloadsThatAreNoLongerNewer() {
        val installed = UpdateFiles.slot(temp.root, "0.9.0", sha).apply { writeText("apk") }
        UpdateFiles.prune(temp.root, "0.8.5")
        assertTrue(installed.exists())
        UpdateFiles.prune(temp.root, "0.9.0")
        assertTrue(temp.root.list()!!.isEmpty())
        assertTrue(UpdateFiles.isNewer("0.9.0", "0.9.0-beta.3"))
        assertFalse(UpdateFiles.isNewer("0.9.0", "0.10.0-beta.1"))
        assertFalse(UpdateFiles.isNewer("0.9.0", "garbage"))
    }
}
