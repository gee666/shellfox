package com.shellfox.mobile

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import com.facebook.react.bridge.Arguments
import com.facebook.react.bridge.BaseActivityEventListener
import com.facebook.react.bridge.Promise
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.bridge.ReactContextBaseJavaModule
import com.facebook.react.bridge.ReactMethod
import com.facebook.react.bridge.UiThreadUtil
import java.io.File
import java.net.URL
import java.security.MessageDigest
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/** Downloads stay private until verified. Only Android's interactive installer may install them. */
class ShellfoxUpdatesModule(private val context: ReactApplicationContext) : ReactContextBaseJavaModule(context) {
    private val busy = AtomicBoolean(false)
    private val stopped = AtomicBoolean(false)
    private val executor = Executors.newSingleThreadExecutor()
    private val root get() = File(context.cacheDir, "updates")
    private val downloader = UpdateDownloader(HttpsUpdateHttp, DOWNLOAD_HOSTS, { stopped.get() || Thread.currentThread().isInterrupted })
    private var pending: Pending? = null
    @Volatile private var progress: Progress? = null
    private data class Progress(val received: Long, val size: Long)
    private data class Pending(val file: File, val sha256: String, val size: Long, val version: String, val promise: Promise)
    private val listener = object : BaseActivityEventListener() {
        override fun onActivityResult(activity: Activity, requestCode: Int, resultCode: Int, data: Intent?) {
            if (requestCode != PERMISSION_REQUEST) return
            val update = pending ?: return
            pending = null
            if (Build.VERSION.SDK_INT >= 26 && !context.packageManager.canRequestPackageInstalls()) {
                fail(update, UpdateFailure("INSTALL_PERMISSION", "Allow installation from Shellfox, then retry."))
            } else verifyAndLaunch(update)
        }
    }

    init {
        context.addActivityEventListener(listener)
        // After an install the app restarts here, so its APK and older downloads go.
        executor.execute { runCatching { installed().versionName?.let { UpdateFiles.prune(root, it) } } }
    }
    override fun getName() = "ShellfoxUpdates"

    @ReactMethod
    fun getVersion(promise: Promise) {
        try { promise.resolve(installed().versionName ?: throw IllegalStateException("Missing app version.")) }
        catch (error: Exception) { promise.reject("VERSION", "Could not read the installed version.", error) }
    }

    @ReactMethod
    fun progress(promise: Promise) {
        val current = progress
        promise.resolve(current?.let {
            Arguments.createMap().apply { putDouble("received", it.received.toDouble()); putDouble("size", it.size.toDouble()) }
        })
    }

    @ReactMethod
    fun install(url: String, sha256: String, size: Double, promise: Promise) = prepare(url, sha256, size, promise, true)

    @ReactMethod
    fun download(url: String, sha256: String, size: Double, promise: Promise) = prepare(url, sha256, size, promise, false)

    private fun prepare(url: String, sha256: String, size: Double, promise: Promise, interactive: Boolean) {
        val match = ASSET_URL.matchEntire(url)
        if (match == null || !sha256.matches(Regex("[a-fA-F0-9]{64}")) || size % 1.0 != 0.0 || size !in 1.0..MAX_BYTES.toDouble()) {
            promise.reject("VALIDATION", "Invalid Shellfox release asset.")
            return
        }
        if (stopped.get()) {
            promise.reject(UpdateFailure.CANCELLED, "Updater stopped.")
            return
        }
        if (!busy.compareAndSet(false, true)) {
            promise.reject("BUSY", "An update is already in progress.")
            return
        }
        val update = Pending(File(""), sha256.lowercase(), size.toLong(), match.groupValues[1], promise)
        executor.execute {
            try {
                val file = UpdateFiles.slot(root, update.version, update.sha256)
                if (file.isFile && !UpdateFiles.matches(file, update.size, update.sha256)) file.delete()
                if (!file.isFile) {
                    progress = Progress(0, update.size)
                    downloader.download(URL(url), file, update.size, update.sha256) { progress = Progress(it, update.size) }
                }
                val ready = update.copy(file = file)
                verify(ready)
                if (stopped.get()) throw UpdateFailure(UpdateFailure.CANCELLED, "Updater stopped.")
                progress = null
                if (!interactive) {
                    busy.set(false)
                    promise.resolve(null)
                    return@execute
                }
                UiThreadUtil.runOnUiThread {
                    try {
                        val activity = context.currentActivity ?: throw UpdateFailure("INSTALL", "Open Shellfox before installing an update.")
                        if (Build.VERSION.SDK_INT >= 26 && !context.packageManager.canRequestPackageInstalls()) {
                            pending = ready
                            activity.startActivityForResult(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                                Uri.parse("package:${context.packageName}")), PERMISSION_REQUEST)
                        } else launch(ready)
                    } catch (error: Exception) { fail(ready, error) }
                }
            } catch (error: Exception) { fail(update, error) }
        }
    }

    private fun verifyAndLaunch(update: Pending) {
        executor.execute {
            try {
                if (!UpdateFiles.matches(update.file, update.size, update.sha256)) {
                    update.file.delete()
                    throw UpdateFailure(UpdateFailure.VERIFICATION, "Release checksum verification failed.")
                }
                verify(update)
                UiThreadUtil.runOnUiThread {
                    try { launch(update) } catch (error: Exception) { fail(update, error) }
                }
            } catch (error: Exception) { fail(update, error) }
        }
    }

    private fun launch(update: Pending) {
        if (stopped.get()) throw UpdateFailure(UpdateFailure.CANCELLED, "Updater stopped.")
        val activity = context.currentActivity ?: throw UpdateFailure("INSTALL", "Open Shellfox before installing an update.")
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", update.file)
        val intent = Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        try { activity.startActivity(intent) }
        catch (error: ActivityNotFoundException) { throw UpdateFailure("INSTALLER_UNAVAILABLE", "No package installer is available.", error) }
        pending = null
        busy.set(false)
        // Keep the file for the installer. The next start or release removes it.
        update.promise.resolve(null)
    }

    private fun fail(update: Pending, error: Exception) {
        pending = null
        progress = null
        busy.set(false)
        val failure = error as? UpdateFailure ?: UpdateFailure("UPDATE", error.message ?: "Update failed.", error)
        update.promise.reject(failure.code, failure.message, failure)
    }

    @Suppress("DEPRECATION")
    private fun installed(): PackageInfo = context.packageManager.getPackageInfo(context.packageName, signatureFlags())

    @Suppress("DEPRECATION")
    private fun signatureFlags(): Int = if (Build.VERSION.SDK_INT >= 28)
        PackageManager.GET_SIGNING_CERTIFICATES else PackageManager.GET_SIGNATURES

    @Suppress("DEPRECATION")
    private fun signers(info: PackageInfo): Set<String> {
        val signatures = if (Build.VERSION.SDK_INT >= 28) info.signingInfo?.apkContentsSigners else info.signatures
        return signatures?.map { UpdateFiles.hex(MessageDigest.getInstance("SHA-256").digest(it.toByteArray())) }?.toSet() ?: emptySet()
    }

    @Suppress("DEPRECATION")
    private fun versionCode(info: PackageInfo): Long = if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else info.versionCode.toLong()

    /** Checks the APK itself. A file that fails is deleted, since its bytes match the release. */
    private fun verify(update: Pending) {
        try {
            val current = installed()
            val candidate = context.packageManager.getPackageArchiveInfo(update.file.absolutePath, signatureFlags())
                ?: error("Invalid APK.")
            require(candidate.packageName == context.packageName && candidate.packageName == "com.shellfox.mobile") { "Wrong APK package." }
            require(candidate.versionName == update.version && versionCode(candidate) > versionCode(current)) { "APK is not a newer release." }
            val trusted = signers(current)
            require(trusted.isNotEmpty() && signers(candidate) == trusted) { "APK signing certificate mismatch." }
            val currentDebug = (current.applicationInfo?.flags ?: 0) and ApplicationInfo.FLAG_DEBUGGABLE != 0
            val candidateDebug = (candidate.applicationInfo?.flags ?: 0) and ApplicationInfo.FLAG_DEBUGGABLE != 0
            require(currentDebug || !candidateDebug) { "Debug APK cannot replace a release build." }
        } catch (error: IllegalArgumentException) {
            update.file.delete()
            throw UpdateFailure(UpdateFailure.VERIFICATION, error.message ?: "Invalid APK.", error)
        } catch (error: IllegalStateException) {
            update.file.delete()
            throw UpdateFailure(UpdateFailure.VERIFICATION, error.message ?: "Invalid APK.", error)
        }
    }

    override fun invalidate() {
        stopped.set(true)
        context.removeActivityEventListener(listener)
        pending?.let { fail(it, UpdateFailure(UpdateFailure.CANCELLED, "Updater stopped. Retry from Shellfox.")) }
        executor.shutdownNow()
        super.invalidate()
    }

    companion object {
        private const val PERMISSION_REQUEST = 52744
        private const val MAX_BYTES = 512L * 1024 * 1024
        private val DOWNLOAD_HOSTS = setOf("github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com")
        private val ASSET_URL = Regex("https://github\\.com/gee666/shellfox/releases/download/v((?:0|[1-9][0-9]*)\\.(?:0|[1-9][0-9]*)\\.(?:0|[1-9][0-9]*))/shellfox-mobile-\\1-android\\.apk")
    }
}
