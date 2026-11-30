package com.poco_ai.agentero

import java.io.File
import java.io.IOException

/**
 * Pure path rules for [VaultStoragePlugin], kept free of Android types so
 * JVM unit tests can cover them.
 */
internal object VaultPaths {
  /** Marks a directory as an Agentero Vault. */
  const val VAULT_MARKER = ".agentero"

  private val ILLEGAL = Regex("[\\\\/:*?\"<>|\\u0000-\\u001f]")

  /** Android and app folders under the private roots that are never a Vault. */
  private val SYSTEM_DIRS = setOf(
    "app_textures",
    "app_webview",
    "cache",
    "code_cache",
    "databases",
    "files",
    "lib",
    "no_backup",
    "shared_prefs",
  )

  /**
   * A name for a new top-level Vault folder. Leading dots are dropped so the
   * Vault itself is never a hidden folder.
   */
  fun vaultName(raw: String?): String? {
    val cleaned = raw.orEmpty()
      .replace(ILLEGAL, "_")
      .trim()
      .trimStart('.')
      .take(80)
      .trim()
    return cleaned.ifEmpty { null }
  }

  /**
   * A child name copied from a SAF tree. Only illegal characters are
   * replaced: `.agentero`, `.agents` and `.git` keep their leading dot, since
   * the Catalog and the Vault identity live there. Names that would address
   * the folder itself or its parent are refused.
   */
  fun entryName(raw: String?): String? {
    val cleaned = raw.orEmpty().replace(ILLEGAL, "_")
    if (cleaned.isBlank() || cleaned == "." || cleaned == "..") return null
    return cleaned
  }

  /**
   * True when the last component of [file] is a symbolic link. java.nio is
   * authoritative (API 26+); API 24-25 fall back to comparing the canonical
   * path inside the canonical parent, which resolves links on Linux.
   */
  fun isLink(file: File): Boolean {
    try {
      return java.nio.file.Files.isSymbolicLink(file.toPath())
    } catch (error: LinkageError) {
      // File.toPath / java.nio.file are missing before API 26.
    }
    val parent = file.absoluteFile.parentFile?.canonicalFile ?: return false
    val inParent = File(parent, file.name)
    return inParent.canonicalPath != inParent.absolutePath
  }

  /**
   * An App-private Vault that may be copied out or deleted: a real directory
   * that is a direct child of one of [roots], is not an Android system
   * folder, and carries [VAULT_MARKER]. The roots themselves, nested paths,
   * `databases`, `shared_prefs`, the Bridge identity folder and links are
   * all refused.
   */
  fun privateVault(path: String, roots: List<File>): File? {
    if (path.isBlank()) return null
    val requested = File(path).absoluteFile
    if (isLink(requested)) return null
    val dir = requested.canonicalFile
    val parent = dir.parentFile ?: return null
    if (roots.none { it.canonicalFile == parent }) return null
    if (dir.name.startsWith('.') || dir.name in SYSTEM_DIRS) return null
    val marker = File(dir, VAULT_MARKER)
    if (!dir.isDirectory || !marker.isDirectory || isLink(marker)) return null
    return dir
  }

  /**
   * Delete [root] without following links: a link is removed as a link, so
   * nothing outside the Vault is reached through one.
   */
  fun deleteTree(root: File) {
    if (!isLink(root) && root.isDirectory) {
      val children = root.listFiles() ?: throw IOException("cannot list ${root.absolutePath}")
      children.forEach { deleteTree(it) }
    }
    if (!root.delete() && root.exists()) throw IOException("could not remove ${root.absolutePath}")
  }
}
