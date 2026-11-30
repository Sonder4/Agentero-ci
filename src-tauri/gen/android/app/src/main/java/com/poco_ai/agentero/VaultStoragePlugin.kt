package com.poco_ai.agentero

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.database.sqlite.SQLiteDatabase
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.FileObserver
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Log
import androidx.activity.result.ActivityResult
import androidx.core.content.ContextCompat
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Local Vault storage on Android tablets (web side: src/lib/vault/android-storage.ts).
 *
 * Shared Vaults are real directories under Documents/Agentero that this
 * install created, so Rust keeps using std::fs, catalog.sqlite and the
 * watcher on plain paths. On Android 11+ creating and editing our own files
 * there needs no permission; API 24-29 use WRITE_EXTERNAL_STORAGE
 * (maxSdkVersion 29 in the manifest).
 *
 * Folders this install did not create (copied from a computer, left by an
 * earlier install, edited by other apps) are only reachable through SAF. They
 * are copied into a new shared Vault (import), never opened via content://.
 *
 * Errors reject with a stable code the web layer maps to UI: CANCELLED,
 * PERMISSION_DENIED, PERMISSION_REVOKED, SHARED_UNAVAILABLE, IMPORT_FAILED,
 * INVALID_PATH, UNSUPPORTED, UNKNOWN.
 */
@TauriPlugin(
  permissions = [
    Permission(
      strings = [
        Manifest.permission.WRITE_EXTERNAL_STORAGE,
        Manifest.permission.READ_EXTERNAL_STORAGE,
      ],
      alias = "storage",
    ),
  ],
)
class VaultStoragePlugin(private val activity: Activity) : Plugin(activity) {
  private val prefs by lazy {
    activity.getSharedPreferences("agentero_vault_storage", Activity.MODE_PRIVATE)
  }

  private class StorageFailure(val code: String, message: String) : Exception(message)

  private class CopyStats {
    var files = 0
    var bytes = 0L
    val skipped = mutableListOf<String>()
  }

  @Command
  fun stagePdf(invoke: Invoke) = background(invoke) {
    try {
      val args = invoke.getArgs()
      val uri = Uri.parse(args.getString("uri"))
      val directory = File(args.getString("directory"))
      require(uri.scheme == "content" && !uri.authority.isNullOrEmpty())
      require(directory.name.startsWith("pdf-import-") && directory.isDirectory)
      require(directory.canonicalFile == File(activity.cacheDir.canonicalFile, directory.name))
      require(directory.parentFile?.canonicalFile == activity.cacheDir.canonicalFile && !VaultPaths.isLink(directory))

      // Require the explicit read grant returned by Android's document picker.
      require(activity.checkUriPermission(
        uri, android.os.Process.myPid(), android.os.Process.myUid(), Intent.FLAG_GRANT_READ_URI_PERMISSION,
      ) == PackageManager.PERMISSION_GRANTED)
      val resolver = activity.contentResolver
      val displayName = try {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
          if (it.moveToFirst()) it.getString(0) else null
        }
      } catch (_: IllegalArgumentException) {
        null
      }
      val cleanName = VaultPaths.entryName(displayName.orEmpty().trim()) ?: "document"
      val stem = if (cleanName.endsWith(".pdf", ignoreCase = true)) cleanName.dropLast(4) else cleanName
      val name = (stem.take(80).trim().trimEnd('.').ifEmpty { "document" }) + ".pdf"
      val target = File(directory, name)
      val input = resolver.openInputStream(uri) ?: throw IOException("PDF stream unavailable")
      val cancelled = File(directory, ".cancelled")
      input.use { stream ->
        target.outputStream().use { output ->
          val buffer = ByteArray(64 * 1024)
          while (!cancelled.exists()) {
            val count = stream.read(buffer)
            if (count < 0) break
            output.write(buffer, 0, count)
          }
        }
      }
      if (cancelled.exists()) throw IOException("PDF import cancelled")
      obj("name" to name)
    } catch (_: Exception) {
      throw StorageFailure("PDF_STAGE_FAILED", "Could not read the selected PDF")
    }
  }

  // region permission

  private fun legacyStorage(): Boolean = Build.VERSION.SDK_INT <= Build.VERSION_CODES.Q

  private fun hasLegacyPermission(): Boolean =
    ContextCompat.checkSelfPermission(activity, Manifest.permission.WRITE_EXTERNAL_STORAGE) ==
      PackageManager.PERMISSION_GRANTED

  /** not-required (API 30+), granted, prompt, denied (may ask again), denied-permanently. */
  private fun permissionState(): String = when {
    !legacyStorage() -> "not-required"
    hasLegacyPermission() -> "granted"
    !prefs.getBoolean(KEY_ASKED, false) -> "prompt"
    activity.shouldShowRequestPermissionRationale(Manifest.permission.WRITE_EXTERNAL_STORAGE) -> "denied"
    else -> "denied-permanently"
  }

  @Command
  fun requestLegacyPermission(invoke: Invoke) {
    if (!legacyStorage() || hasLegacyPermission()) {
      invoke.resolve(obj("permission" to permissionState()))
      return
    }
    prefs.edit().putBoolean(KEY_ASKED, true).apply()
    requestPermissionForAlias("storage", invoke, "storagePermissionResult")
  }

  @PermissionCallback
  fun storagePermissionResult(invoke: Invoke) {
    invoke.resolve(obj("permission" to permissionState()))
  }

  @Command
  fun openAppSettings(invoke: Invoke) {
    activity.runOnUiThread {
      try {
        val intent = Intent(
          Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
          Uri.fromParts("package", activity.packageName, null),
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity.startActivity(intent)
        invoke.resolve()
      } catch (error: Exception) {
        invoke.reject(error.message ?: error.toString(), "UNSUPPORTED")
      }
    }
  }

  // endregion

  // region shared directory

  private fun sharedRoot(): File =
    File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS), ROOT_NAME)

  private fun sharedAvailable(): Boolean =
    Environment.getExternalStorageState() == Environment.MEDIA_MOUNTED

  @Command
  fun storageInfo(invoke: Invoke) {
    background(invoke) {
      val root = sharedRoot()
      val vaults = JSArray()
      val orphaned = JSArray()
      if (sharedAvailable() && (!legacyStorage() || hasLegacyPermission())) {
        // Directories stay visible after a reinstall but their files belong to
        // the old install and are hidden by scoped storage. A Vault whose
        // AGENTS.md cannot be read must be imported through SAF again.
        root.listFiles()
          ?.filter { it.isDirectory && File(it, ".agentero").isDirectory }
          ?.sortedBy { it.name.lowercase() }
          ?.forEach {
            val entry = obj("name" to it.name, "path" to it.absolutePath)
            val agents = File(it, "AGENTS.md")
            if (agents.isFile && agents.canRead() && it.canWrite()) vaults.put(entry) else orphaned.put(entry)
          }
      }
      obj(
        "sdkInt" to Build.VERSION.SDK_INT,
        "sharedRoot" to root.absolutePath,
        "sharedAvailable" to sharedAvailable(),
        "permission" to permissionState(),
        "sharedVaults" to vaults,
        "orphanedVaults" to orphaned,
      )
    }
  }

  /** Allocate a fresh, writable Vault directory under Documents/Agentero. */
  @Command
  fun ensureSharedDir(invoke: Invoke) {
    val name = invoke.getArgs().optString("name", "")
    background(invoke) {
      val dir = allocateVaultDir(name)
      obj("path" to dir.absolutePath, "name" to dir.name)
    }
  }

  private fun requireSharedRoot(): File {
    if (!sharedAvailable()) {
      throw StorageFailure("SHARED_UNAVAILABLE", "external storage is ${Environment.getExternalStorageState()}")
    }
    if (legacyStorage() && !hasLegacyPermission()) {
      throw StorageFailure("PERMISSION_DENIED", "storage permission is not granted")
    }
    val root = sharedRoot()
    if (!root.isDirectory && !root.mkdirs()) {
      throw StorageFailure("SHARED_UNAVAILABLE", "cannot create ${root.absolutePath}")
    }
    return root
  }

  /**
   * A directory left by an earlier install exists but is not ours after a
   * reinstall (scoped storage drops ownership), so never reuse an existing
   * name: take the first free "<name>", "<name> 2", ... that passes a write
   * probe.
   */
  private fun allocateVaultDir(rawName: String?): File {
    val root = requireSharedRoot()
    val base = sanitizeName(rawName) ?: DEFAULT_VAULT
    for (index in 1..MAX_SUFFIX) {
      val dir = File(root, if (index == 1) base else "$base $index")
      if (dir.exists()) continue
      if (dir.mkdirs() && probeWritable(dir)) return dir
      dir.delete()
    }
    throw StorageFailure("SHARED_UNAVAILABLE", "no writable folder under ${root.absolutePath}")
  }

  private fun probeWritable(dir: File): Boolean = try {
    val probe = File(dir, ".agentero-probe")
    probe.writeText("ok")
    probe.delete()
  } catch (error: IOException) {
    false
  } catch (error: SecurityException) {
    false
  }

  // endregion

  // region SAF import (plan b)

  @Command
  fun pickTree(invoke: Invoke) {
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).addFlags(
      Intent.FLAG_GRANT_READ_URI_PERMISSION or
        Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION or
        Intent.FLAG_GRANT_PREFIX_URI_PERMISSION,
    )
    activity.runOnUiThread {
      try {
        startActivityForResult(invoke, intent, "pickTreeResult")
      } catch (error: Exception) {
        invoke.reject(error.message ?: "no document picker", "UNSUPPORTED")
      }
    }
  }

  @ActivityCallback
  fun pickTreeResult(invoke: Invoke, result: ActivityResult) {
    val uri = result.data?.data
    if (result.resultCode != Activity.RESULT_OK || uri == null) {
      invoke.reject("folder selection cancelled", "CANCELLED")
      return
    }
    try {
      // Keeps the grant across a process restart between pick and import.
      activity.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
    } catch (error: SecurityException) {
      Log.w(TAG, "Could not persist folder access; using the one-time grant", error)
    }
    invoke.resolve(obj("uri" to uri.toString(), "name" to (treeDisplayName(uri) ?: DEFAULT_VAULT)))
  }

  /**
   * Copy the picked tree into a new shared Vault. The source is never
   * written. On failure the partial copy is removed and the source remains
   * the only copy, so nothing is lost silently.
   */
  @Command
  fun importTree(invoke: Invoke) {
    val args = invoke.getArgs()
    val raw = args.optString("uri", "")
    val name = args.optString("name", "")
    if (raw.isEmpty()) {
      invoke.reject("missing folder uri", "INVALID_PATH")
      return
    }
    background(invoke) {
      val tree = Uri.parse(raw)
      val rootId = try {
        DocumentsContract.getTreeDocumentId(tree)
      } catch (error: IllegalArgumentException) {
        throw StorageFailure("INVALID_PATH", "not a folder uri: $raw")
      }
      val dest = allocateVaultDir(name)
      val stats = CopyStats()
      try {
        copyTree(tree, rootId, dest, stats, 0)
      } catch (error: Exception) {
        dest.deleteRecursively()
        throw when (error) {
          is StorageFailure -> error
          is SecurityException -> StorageFailure("PERMISSION_REVOKED", error.message ?: "folder access revoked")
          else -> StorageFailure("IMPORT_FAILED", error.message ?: error.toString())
        }
      }
      releaseTree(tree)
      val skipped = JSArray()
      stats.skipped.take(MAX_REPORTED_SKIPS).forEach { skipped.put(it) }
      Log.i(TAG, "Imported ${stats.files} files (${stats.bytes} bytes) into ${dest.absolutePath}")
      obj(
        "path" to dest.absolutePath,
        "name" to dest.name,
        "files" to stats.files,
        "bytes" to stats.bytes,
        "skipped" to skipped,
      )
    }
  }

  private fun copyTree(tree: Uri, docId: String, dest: File, stats: CopyStats, depth: Int) {
    if (depth > MAX_DEPTH) throw StorageFailure("IMPORT_FAILED", "folder nesting is too deep")
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, docId)
    val columns = arrayOf(
      DocumentsContract.Document.COLUMN_DOCUMENT_ID,
      DocumentsContract.Document.COLUMN_DISPLAY_NAME,
      DocumentsContract.Document.COLUMN_MIME_TYPE,
      DocumentsContract.Document.COLUMN_LAST_MODIFIED,
    )
    val cursor = activity.contentResolver.query(children, columns, null, null, null)
      ?: throw if (isPersisted(tree)) {
        StorageFailure("IMPORT_FAILED", "cannot list ${dest.name}")
      } else {
        StorageFailure("PERMISSION_REVOKED", "folder access was revoked")
      }
    cursor.use {
      while (it.moveToNext()) {
        val id = it.getString(0) ?: continue
        // Keep leading dots: .agentero holds the Catalog and Vault identity.
        val name = VaultPaths.entryName(it.getString(1)) ?: continue
        val mime = it.getString(2)
        val modified = if (it.isNull(3)) 0L else it.getLong(3)
        if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
          val sub = File(dest, name)
          if (!sub.isDirectory && !sub.mkdirs()) throw IOException("cannot create ${sub.name}")
          copyTree(tree, id, sub, stats, depth + 1)
        } else if (skipOnCopy(name)) {
          stats.skipped.add(name)
        } else {
          val target = uniqueChild(dest, name)
          val source = DocumentsContract.buildDocumentUriUsingTree(tree, id)
          val input = activity.contentResolver.openInputStream(source)
            ?: throw IOException("cannot read $name")
          input.use { stream -> FileOutputStream(target).use { out -> stream.copyTo(out) } }
          if (modified > 0) target.setLastModified(modified)
          stats.files += 1
          stats.bytes += target.length()
        }
      }
    }
  }

  private fun isPersisted(tree: Uri): Boolean =
    activity.contentResolver.persistedUriPermissions.any { it.uri == tree && it.isReadPermission }

  private fun releaseTree(tree: Uri) {
    if (!isPersisted(tree)) return
    try {
      activity.contentResolver.releasePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
    } catch (error: SecurityException) {
      Log.w(TAG, "Could not release folder access", error)
    }
  }

  private fun treeDisplayName(tree: Uri): String? = try {
    val doc = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
    activity.contentResolver.query(
      doc,
      arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
      null,
      null,
      null,
    )?.use { if (it.moveToFirst()) sanitizeName(it.getString(0)) else null }
  } catch (error: Exception) {
    null
  }

  // endregion

  // region private -> shared move

  /** Copy an App-private Vault into a new shared Vault; the source is kept. */
  @Command
  fun copyToShared(invoke: Invoke) {
    val args = invoke.getArgs()
    val source = args.optString("source", "")
    val name = args.optString("name", "")
    background(invoke) {
      val src = privateDir(source) ?: throw StorageFailure("INVALID_PATH", "not an App private Vault: $source")
      val dest = allocateVaultDir(name.ifBlank { src.name })
      val stats = CopyStats()
      try {
        copyFiles(src, dest, stats, 0)
        val (files, bytes) = measure(dest)
        if (files != stats.files || bytes != stats.bytes) {
          throw IOException("copy verification failed ($files/${stats.files} files)")
        }
      } catch (error: Exception) {
        dest.deleteRecursively()
        throw if (error is StorageFailure) error else StorageFailure("IMPORT_FAILED", error.message ?: error.toString())
      }
      obj("path" to dest.absolutePath, "name" to dest.name, "files" to stats.files, "bytes" to stats.bytes)
    }
  }

  /** Remove an App-private Vault after it was copied and reopened elsewhere. */
  @Command
  fun deletePrivateDir(invoke: Invoke) {
    val path = invoke.getArgs().optString("path", "")
    background(invoke) {
      val dir = privateDir(path) ?: throw StorageFailure("INVALID_PATH", "not an App private Vault: $path")
      try {
        VaultPaths.deleteTree(dir)
      } catch (error: IOException) {
        throw StorageFailure("UNKNOWN", error.message ?: "could not remove ${dir.absolutePath}")
      }
      null
    }
  }

  /**
   * Only a Vault directly under an App storage root, marked with .agentero.
   * System folders (databases, shared_prefs, the Bridge identity) never are.
   */
  private fun privateDir(path: String): File? {
    val roots = listOfNotNull(
      File(activity.applicationInfo.dataDir),
      activity.filesDir,
      activity.getExternalFilesDir(null),
    )
    return VaultPaths.privateVault(path, roots)
  }

  private fun copyFiles(src: File, dest: File, stats: CopyStats, depth: Int) {
    if (depth > MAX_DEPTH) throw IOException("folder nesting is too deep")
    val entries = src.listFiles() ?: throw IOException("cannot list ${src.absolutePath}")
    for (entry in entries) {
      val target = File(dest, entry.name)
      if (VaultPaths.isLink(entry)) {
        // A link could expose private App files in public Documents.
        stats.skipped.add(entry.name)
      } else if (entry.isDirectory) {
        if (!target.isDirectory && !target.mkdirs()) throw IOException("cannot create ${target.name}")
        copyFiles(entry, target, stats, depth + 1)
      } else if (skipOnCopy(entry.name)) {
        stats.skipped.add(entry.name)
      } else {
        entry.copyTo(target, overwrite = false)
        target.setLastModified(entry.lastModified())
        stats.files += 1
        stats.bytes += target.length()
      }
    }
  }

  private fun measure(dir: File): Pair<Int, Long> {
    var files = 0
    var bytes = 0L
    dir.walkTopDown().filter { it.isFile }.forEach {
      files += 1
      bytes += it.length()
    }
    return files to bytes
  }

  // endregion

  // region diagnostics

  /**
   * Check SQLite WAL and inotify on the shared FUSE mount. Only writes from
   * this process are observed here; edits by other apps are covered by the
   * foreground rescan in the web layer.
   */
  @Command
  fun probeShared(invoke: Invoke) {
    background(invoke) {
      val dir = File(requireSharedRoot(), ".agentero-probe-${System.nanoTime()}")
      if (!dir.mkdirs()) throw StorageFailure("SHARED_UNAVAILABLE", "cannot create probe folder")
      try {
        val journal = probeWal(dir)
        val inotify = probeInotify(dir)
        Log.i(TAG, "Shared storage probe: journal=$journal inotify=$inotify sdk=${Build.VERSION.SDK_INT}")
        obj("journalMode" to journal, "wal" to (journal == "wal"), "inotify" to inotify, "path" to dir.parent)
      } finally {
        dir.deleteRecursively()
      }
    }
  }

  private fun probeWal(dir: File): String = try {
    val db = SQLiteDatabase.openOrCreateDatabase(File(dir, "probe.sqlite"), null)
    try {
      db.enableWriteAheadLogging()
      db.execSQL("CREATE TABLE probe(v TEXT)")
      db.execSQL("INSERT INTO probe VALUES('ok')")
      val mode = db.rawQuery("PRAGMA journal_mode", null).use { if (it.moveToFirst()) it.getString(0) else "unknown" }
      val read = db.rawQuery("SELECT v FROM probe", null).use { it.moveToFirst() && it.getString(0) == "ok" }
      if (read) mode.lowercase() else "read-failed"
    } finally {
      db.close()
    }
  } catch (error: Exception) {
    "error: ${error.message}"
  }

  @Suppress("DEPRECATION")
  private fun probeInotify(dir: File): Boolean {
    val latch = CountDownLatch(1)
    val observer = object : FileObserver(dir.absolutePath, FileObserver.CREATE or FileObserver.CLOSE_WRITE) {
      override fun onEvent(event: Int, path: String?) {
        if (path == "inotify-probe") latch.countDown()
      }
    }
    observer.startWatching()
    return try {
      File(dir, "inotify-probe").writeText("x")
      latch.await(1500, TimeUnit.MILLISECONDS)
    } catch (error: Exception) {
      false
    } finally {
      observer.stopWatching()
    }
  }

  // endregion

  private fun background(invoke: Invoke, work: () -> JSObject?) {
    Thread({
      try {
        val result = work()
        if (result == null) invoke.resolve() else invoke.resolve(result)
      } catch (error: StorageFailure) {
        Log.w(TAG, "Vault storage ${error.code}: ${error.message}")
        invoke.reject(error.message, error.code)
      } catch (error: SecurityException) {
        Log.w(TAG, "Vault storage access revoked", error)
        invoke.reject(error.message ?: "access revoked", "PERMISSION_REVOKED")
      } catch (error: Exception) {
        Log.w(TAG, "Vault storage failed", error)
        invoke.reject(error.message ?: error.toString(), "UNKNOWN")
      }
    }, "agentero-vault-storage").start()
  }

  private fun obj(vararg pairs: Pair<String, Any?>): JSObject {
    val result = JSObject()
    for ((key, value) in pairs) result.put(key, value)
    return result
  }

  companion object {
    private const val TAG = "AgenteroStorage"
    private const val KEY_ASKED = "legacy_permission_asked"
    private const val ROOT_NAME = "Agentero"
    private const val DEFAULT_VAULT = "Vault"
    private const val MAX_SUFFIX = 99
    private const val MAX_DEPTH = 64
    private const val MAX_REPORTED_SKIPS = 50

    /** SQLite rebuilds -shm on open; -wal and -journal hold committed data and are copied. */
    private fun skipOnCopy(name: String): Boolean = name.endsWith("-shm")

    private fun uniqueChild(dir: File, name: String): File {
      var candidate = File(dir, name)
      if (!candidate.exists()) return candidate
      val dot = name.lastIndexOf('.').takeIf { it > 0 } ?: name.length
      for (index in 2..MAX_SUFFIX) {
        candidate = File(dir, "${name.substring(0, dot)} ($index)${name.substring(dot)}")
        if (!candidate.exists()) return candidate
      }
      throw IOException("too many files named $name")
    }

    /** Top-level Vault folder names only; SAF children use VaultPaths.entryName. */
    internal fun sanitizeName(raw: String?): String? = VaultPaths.vaultName(raw)
  }
}
