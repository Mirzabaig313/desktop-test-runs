package dev.framebind.plugin.securestore

import java.io.Closeable
import java.io.File
import java.nio.file.Path

/** What a put would find under a name. */
internal enum class Kept {
    NOTHING,

    /** A secret, which a put replaces, also when it is damaged. */
    SECRET,

    /** A secret in a form that a newer version of the app wrote. A put leaves it alone. */
    UNKNOWN_VERSION,
}

/**
 * The files of the store: `<name>.blob` for each secret, in the folder [FOLDER] below [parent],
 * which is the app's folder that no backup takes.
 *
 * [open] holds the lock of the file [LOCK_FILE] until its answer is closed, so the processes of an
 * app take turns, the making of the key included. A lock file keeps out other processes only: in
 * this process [Turns] lets one call at a time come here.
 *
 * Every failure of the file system is [StoreErrorCode.IO].
 */
internal class BlobFiles(private val parent: () -> File, private val disk: Disk) {
    /** The folder's own name is known to be kept. Read and written by one call at a time. */
    private var isFolderKept = false

    /**
     * The files, for one call. [makesFolder] is false for a call that stores nothing: with no
     * folder it then finds no secret, and leaves none behind.
     */
    fun open(makesFolder: Boolean): OpenBlobs = onDisk {
        val above = parent().toPath()
        val folder = above.resolve(FOLDER)
        if (makesFolder) {
            disk.makeFolder(folder)
            // Also for a folder that was there: who made it can have been killed before this.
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

        /** No name of a secret starts with a dot, and no file of one ends like this. */
        const val LOCK_FILE = ".lock"

        /** Behind every name, so no name of a secret is a file's own name. */
        const val BLOB_END = ".blob"
        const val TEMPORARY_END = ".blob.tmp"
    }
}

/** The files while [lock] is held; with no [lock] the folder [folder] is not there. */
internal class OpenBlobs(
    private val disk: Disk,
    private val folder: Path,
    private val lock: Closeable?,
) : Closeable {
    /** What is kept under [name], by its first bytes. */
    fun look(name: String): Kept = onDisk {
        val file = blob(name)
        when {
            lock == null || !disk.isThere(file) -> Kept.NOTHING
            BlobCodec.formOf(disk.read(file, BlobCodec.HEAD_BYTES)) == BlobForm.UNKNOWN_VERSION ->
                Kept.UNKNOWN_VERSION
            else -> Kept.SECRET
        }
    }

    /** How many secrets are kept, in whatever form. */
    fun count(): Int = onDisk { disk.names(folder).count { it.endsWith(BlobFiles.BLOB_END) } }

    /**
     * The file of [name], or null when there is none. Of a file over the largest size it reads one
     * byte more than that, which [BlobCodec.decode] refuses.
     */
    fun read(name: String): ByteArray? = onDisk {
        val file = blob(name)
        if (lock == null || !disk.isThere(file)) return null
        disk.read(file, BlobCodec.MAX_BLOB_BYTES + 1)
    }

    /**
     * Keeps [bytes] as the file of [name]. The new file is whole and kept before it takes the
     * name, so a kill at any step leaves the old file or the new one.
     *
     * [isWanted] is asked last before the name is taken: a call that was cancelled by then stores
     * nothing. After a failure from the rename on, either file can be there.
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

    /** Deletes the file of [name], in whatever form, and what a killed put of it left. */
    fun delete(name: String): Boolean = onDisk {
        if (lock == null) return false
        val wasThere = disk.delete(blob(name))
        disk.delete(temporary(name))
        disk.syncFolder(folder)
        wasThere
    }

    /** Deletes the files of every secret, in whatever form, and what killed puts left. */
    fun deleteAll() = onDisk {
        for (file in disk.names(folder)) {
            if (isOfASecret(file)) disk.delete(folder.resolve(file))
        }
        disk.syncFolder(folder)
    }

    /**
     * Deletes what killed puts left. Under the lock no put is at work, so every temporary file is
     * such a one. It holds a secret in its encrypted form only, and one that stays is tried again
     * by the next call, so a failure here fails no call.
     */
    fun sweep() = tidy {
        for (file in disk.names(folder)) {
            if (file.endsWith(BlobFiles.TEMPORARY_END)) disk.delete(folder.resolve(file))
        }
    }

    /**
     * Lets the next process come. Nothing is written through the lock, so a failure loses nothing,
     * and it must not turn a secret that was just read into an error that leaves it in memory.
     */
    override fun close() = tidy { lock?.close() }

    private fun blob(name: String): Path = folder.resolve(name + BlobFiles.BLOB_END)

    private fun temporary(name: String): Path = folder.resolve(name + BlobFiles.TEMPORARY_END)

    private fun isOfASecret(file: String): Boolean =
        file.endsWith(BlobFiles.BLOB_END) || file.endsWith(BlobFiles.TEMPORARY_END)
}

/** Runs calls of the file system: each failure is [StoreErrorCode.IO]. */
private inline fun <T> onDisk(run: () -> T): T = try {
    run()
} catch (e: StoreException) {
    throw e
} catch (e: Exception) {
    throw StoreException(StoreErrorCode.IO)
}

/** Runs a clean-up whose failure changes no answer. */
private inline fun tidy(run: () -> Unit) {
    try {
        run()
    } catch (e: Exception) {
        // The caller's doc says why nothing is lost by it.
    }
}
