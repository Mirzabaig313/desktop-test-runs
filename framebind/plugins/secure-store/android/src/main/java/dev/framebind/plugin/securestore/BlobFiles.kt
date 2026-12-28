package dev.framebind.plugin.securestore

import java.io.Closeable
import java.io.File
import java.nio.file.Path

internal enum class Kept {
    NOTHING,

    SECRET,

    /** Written by a newer version of the app. A put leaves it alone. */
    UNKNOWN_VERSION,
}

/**
 * One `<name>.blob` per secret, in [FOLDER] under [parent], the app's no-backup folder. [open]
 * holds [LOCK_FILE]'s lock until closed, so the app's processes take turns, key creation included.
 * The file lock only excludes other processes; in this one [Turns] does. Every file system failure
 * is [StoreErrorCode.IO].
 */
internal class BlobFiles(private val parent: () -> File, private val disk: Disk) {
    /** One call at a time uses this. */
    private var isFolderKept = false

    /** With [makesFolder] false a missing folder stays missing. */
    fun open(makesFolder: Boolean): OpenBlobs = onDisk {
        val above = parent().toPath()
        val folder = above.resolve(FOLDER)
        if (makesFolder) {
            disk.makeFolder(folder)
            // Also for an existing folder: its maker may have been killed before this.
            if (!isFolderKept) disk.syncFolder(above)
            isFolderKept = true
        } else if (!disk.isThere(folder)) {
            return OpenBlobs(disk, folder, null)
        }
        val blobs = OpenBlobs(disk, folder, disk.lock(folder.resolve(LOCK_FILE)))
        try {
            blobs.sweep()
        } catch (e: Throwable) {
            // A lock left behind would refuse every later call of this process.
            blobs.close()
            throw e
        }
        blobs
    }

    companion object {
        const val FOLDER = "framebind-secure-store"

        /** Secret names cannot start with a dot. */
        const val LOCK_FILE = ".lock"

        /** Keeps a secret's name from being a file's whole name. */
        const val BLOB_END = ".blob"
        const val TEMPORARY_END = ".blob.tmp"
    }
}

internal class OpenBlobs(
    private val disk: Disk,
    private val folder: Path,
    private val lock: Closeable?,
) : Closeable {
    fun look(name: String): Kept = onDisk {
        val file = blob(name)
        when {
            lock == null || !disk.isThere(file) -> Kept.NOTHING
            BlobCodec.formOf(disk.read(file, BlobCodec.HEAD_BYTES)) == BlobForm.UNKNOWN_VERSION ->
                Kept.UNKNOWN_VERSION
            else -> Kept.SECRET
        }
    }

    fun count(): Int = onDisk { disk.names(folder).count { it.endsWith(BlobFiles.BLOB_END) } }

    /** Reads at most one byte over the largest size, which [BlobCodec.decode] refuses. */
    fun read(name: String): ByteArray? = onDisk {
        val file = blob(name)
        if (lock == null || !disk.isThere(file)) return null
        disk.read(file, BlobCodec.MAX_BLOB_BYTES + 1)
    }

    /**
     * The new file is written and synced before the rename, so a kill leaves the old or the new
     * one. [isWanted] is asked just before the rename. After a failure from the rename on, either
     * may be there.
     */
    fun write(name: String, bytes: ByteArray, isWanted: () -> Boolean) {
        val temporary = temporary(name)
        onDisk { disk.delete(temporary) }
        try {
            onDisk {
                disk.create(temporary).use { file ->
                    file.write(bytes)
                    file.keep()
                }
            }
            if (!isWanted()) throw StoreException(StoreErrorCode.CANCELLED)
            onDisk { disk.rename(temporary, blob(name)) }
        } catch (e: StoreException) {
            tidy { disk.delete(temporary) }
            throw e
        }
        onDisk { disk.syncFolder(folder) }
    }

    /** Also what a killed put of it left. */
    fun delete(name: String): Boolean = onDisk {
        if (lock == null) return false
        val wasThere = disk.delete(blob(name))
        disk.delete(temporary(name))
        disk.syncFolder(folder)
        wasThere
    }

    fun deleteAll() = onDisk {
        for (file in disk.names(folder)) {
            if (isOfASecret(file)) disk.delete(folder.resolve(file))
        }
        disk.syncFolder(folder)
    }

    /**
     * Under the lock every temporary file is a killed put's leftover. It holds only ciphertext and
     * a later call tries again, so a failure is ignored.
     */
    fun sweep() = tidy {
        for (file in disk.names(folder)) {
            if (file.endsWith(BlobFiles.TEMPORARY_END)) disk.delete(folder.resolve(file))
        }
    }

    /**
     * A failed close loses nothing and must not turn a secret just read into an error that leaves
     * it in memory.
     */
    override fun close() = tidy { lock?.close() }

    private fun blob(name: String): Path = folder.resolve(name + BlobFiles.BLOB_END)

    private fun temporary(name: String): Path = folder.resolve(name + BlobFiles.TEMPORARY_END)

    private fun isOfASecret(file: String): Boolean =
        file.endsWith(BlobFiles.BLOB_END) || file.endsWith(BlobFiles.TEMPORARY_END)
}

private inline fun <T> onDisk(run: () -> T): T = try {
    run()
} catch (e: StoreException) {
    throw e
} catch (e: Exception) {
    throw StoreException(StoreErrorCode.IO)
}

private inline fun tidy(run: () -> Unit) {
    try {
        run()
    } catch (e: Exception) {
        // Ignored: a clean-up changes no answer.
    }
}
