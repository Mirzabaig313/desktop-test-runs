package dev.framebind.plugin.securestore

import java.io.Closeable
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.channels.FileChannel
import java.nio.file.FileAlreadyExistsException
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.NoSuchFileException
import java.nio.file.Path
import java.nio.file.StandardCopyOption
import java.nio.file.StandardOpenOption
import java.nio.file.attribute.BasicFileAttributes

/**
 * The calls of the file system that the store makes, each one step: a process that is killed has
 * made the steps before it and none after.
 */
internal interface Disk {
    /** Whether [path] is there. "No" is certain: a doubt is an exception. */
    @Throws(IOException::class)
    fun isThere(path: Path): Boolean

    /** Makes the folder [path]; nothing when it is there. */
    @Throws(IOException::class)
    fun makeFolder(path: Path)

    /** Waits until no other process holds the lock of the file [path], and holds it. */
    @Throws(IOException::class)
    fun lock(path: Path): Closeable

    /** The names in the folder [path]. */
    @Throws(IOException::class)
    fun names(path: Path): List<String>

    /** The first [max] bytes of the file [path], or all it has. */
    @Throws(IOException::class)
    fun read(path: Path, max: Int): ByteArray

    /** Makes the empty file [path], which is not there. */
    @Throws(IOException::class)
    fun create(path: Path): NewFile

    /** Gives the file [from] the name [to], in place of a file that has it, in one step. */
    @Throws(IOException::class)
    fun rename(from: Path, to: Path)

    /** Deletes the file [path]; whether it was there. */
    @Throws(IOException::class)
    fun delete(path: Path): Boolean

    /** Waits until the names in the folder [path] are kept as they are now. */
    @Throws(IOException::class)
    fun syncFolder(path: Path)
}

/** A file that was just made. [write] and [keep] are two steps on the one open file. */
internal interface NewFile : Closeable {
    @Throws(IOException::class)
    fun write(bytes: ByteArray)

    /** Waits until the file's bytes are on the disk, and survive a power cut. */
    @Throws(IOException::class)
    fun keep()
}

/**
 * The real one, on `java.nio.file` and not on `java.io.File`, whose `exists` and `delete` answer
 * false for every failure.
 */
internal object FileDisk : Disk {
    override fun isThere(path: Path): Boolean = try {
        Files.readAttributes(path, BasicFileAttributes::class.java, LinkOption.NOFOLLOW_LINKS)
        true
    } catch (e: NoSuchFileException) {
        false
    }

    override fun makeFolder(path: Path) {
        try {
            Files.createDirectory(path)
        } catch (e: FileAlreadyExistsException) {
            // Made by an earlier call or by another process.
        }
    }

    override fun lock(path: Path): Closeable {
        val channel = FileChannel.open(path, StandardOpenOption.CREATE, StandardOpenOption.WRITE)
        try {
            channel.lock()
        } catch (e: Throwable) {
            channel.close()
            throw e
        }
        // The lock ends with its channel, and with the process.
        return channel
    }

    override fun names(path: Path): List<String> =
        Files.newDirectoryStream(path).use { entries -> entries.map { it.fileName.toString() } }

    override fun read(path: Path, max: Int): ByteArray =
        FileChannel.open(path, StandardOpenOption.READ).use { file ->
            val buffer = ByteBuffer.allocate(max)
            while (buffer.hasRemaining()) {
                if (file.read(buffer) < 0) break
            }
            buffer.array().copyOf(buffer.position())
        }

    override fun create(path: Path): NewFile {
        val options = arrayOf(StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE)
        val file = FileChannel.open(path, *options)
        return object : NewFile, Closeable by file {
            override fun write(bytes: ByteArray) {
                val buffer = ByteBuffer.wrap(bytes)
                while (buffer.hasRemaining()) file.write(buffer)
            }

            override fun keep() = file.force(true)
        }
    }

    override fun rename(from: Path, to: Path) {
        Files.move(from, to, StandardCopyOption.ATOMIC_MOVE)
    }

    override fun delete(path: Path): Boolean = Files.deleteIfExists(path)

    override fun syncFolder(path: Path) =
        FileChannel.open(path, StandardOpenOption.READ).use { it.force(true) }
}
