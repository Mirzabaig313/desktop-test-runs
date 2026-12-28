package dev.framebind.gradle;

import java.io.ByteArrayOutputStream;
import java.io.Closeable;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.List;
import java.util.concurrent.TimeUnit;

/**
 * Runs a tool to its end and reads its output into memory, within limits. A tool that prints too
 * much or runs too long is killed. Error output past its limit is dropped while the tool runs on.
 *
 * <p>The reads never block, so a child process that keeps a pipe open after the tool has ended does
 * not hold up the build.
 */
final class BoundedProcess {
    /** The most bytes read at a time. The output can pass its limit by this much. */
    static final int READ_BUFFER_BYTES = 8 * 1024;

    /** A failure needs only the start of the error output. */
    static final int MAX_ERROR_BYTES = 64 * 1024;

    private static final int INITIAL_CAPTURE_BYTES = 64 * 1024;

    /** The longest array that most JVMs allocate. */
    static final long MAX_CAP_BYTES = Integer.MAX_VALUE - 8;

    /** How long to wait for the tool when there was nothing to read. */
    private static final long IDLE_WAIT_MS = 10;

    private BoundedProcess() {}

    /**
     * The limits of one run.
     *
     * @param timeout how long the tool may run
     * @param maxOutputBytes the most output, past which the tool is killed
     * @param maxErrorBytes the most error output kept
     */
    record Limits(Duration timeout, long maxOutputBytes, long maxErrorBytes) {
        Limits {
            if (maxOutputBytes < 0
                    || maxErrorBytes < 0
                    || maxOutputBytes > MAX_CAP_BYTES
                    || maxErrorBytes > MAX_CAP_BYTES) {
                throw new IllegalArgumentException("a byte limit is out of range");
            }
        }
    }

    enum Ending {
        /** The tool exited by itself. */
        EXITED,
        /** The tool ran past {@link Limits#timeout} and was killed. */
        TIMED_OUT,
        /** The tool printed more than {@link Limits#maxOutputBytes} and was killed. */
        OUTPUT_PAST_CAP
    }

    /**
     * What a run produced.
     *
     * @param ending how it ended
     * @param exitCode the exit code, or -1 when the tool was killed
     * @param output the output, up to {@link Limits#maxOutputBytes}
     * @param errorStart the start of the error output
     * @param errorCut whether the error output was longer than that
     */
    record Result(
            Ending ending, int exitCode, byte[] output, byte[] errorStart, boolean errorCut) {}

    /**
     * Reads the output of {@code process} until it exits or passes a limit. Its input is closed
     * first, so that a tool that reads it does not wait.
     *
     * @throws IOException when a pipe cannot be read
     * @throws InterruptedException when the wait is interrupted
     */
    static Result run(Process process, Limits limits) throws IOException, InterruptedException {
        long deadline = System.nanoTime() + limits.timeout().toNanos();
        Capture output = new Capture(process.getInputStream(), limits.maxOutputBytes());
        Capture error = new Capture(process.getErrorStream(), limits.maxErrorBytes());
        boolean finished = false;
        Throwable pending = null;
        try {
            process.getOutputStream().close();
            while (true) {
                boolean exited = !process.isAlive();
                // One more pass after the exit takes what the tool wrote last.
                boolean read = output.step() | error.step();
                if (output.passedTheCap()) {
                    return stopped(process, Ending.OUTPUT_PAST_CAP, output, error);
                }
                if (exited && !read) {
                    finished = true;
                    return new Result(
                            Ending.EXITED,
                            process.exitValue(),
                            output.bytes(),
                            error.bytes(),
                            error.cut());
                }
                long left = deadline - System.nanoTime();
                if (left <= 0) {
                    return stopped(process, Ending.TIMED_OUT, output, error);
                }
                if (!read) {
                    process.waitFor(
                            Math.min(left, TimeUnit.MILLISECONDS.toNanos(IDLE_WAIT_MS)),
                            TimeUnit.NANOSECONDS);
                }
            }
        } catch (Throwable t) {
            pending = t;
            throw t;
        } finally {
            if (!finished && process.isAlive()) {
                Executables.killTree(process);
            }
            IOException closeFailure = closeStreams(process);
            // Not a reason to fail, since the run has all that it reads.
            if (closeFailure != null && pending != null) {
                pending.addSuppressed(closeFailure);
            }
        }
    }

    /** Closes every pipe and returns the first failure, or null. */
    private static IOException closeStreams(Process process) {
        IOException first = null;
        for (Closeable stream :
                List.of(
                        process.getOutputStream(),
                        process.getInputStream(),
                        process.getErrorStream())) {
            try {
                stream.close();
            } catch (IOException e) {
                if (first == null) {
                    first = e;
                } else {
                    first.addSuppressed(e);
                }
            }
        }
        return first;
    }

    /** Decodes {@code bytes} and refuses what is not UTF-8. */
    static String utf8(byte[] bytes) throws CharacterCodingException {
        return StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString();
    }

    private static Result stopped(Process process, Ending ending, Capture output, Capture error)
            throws InterruptedException {
        Executables.killAndWait(process);
        return new Result(ending, -1, output.bytes(), error.bytes(), error.cut());
    }

    /** The bytes of one stream up to a limit, and a count of all. */
    private static final class Capture {
        private final InputStream in;
        private final long cap;
        private final ByteArrayOutputStream kept;
        private final byte[] buffer = new byte[READ_BUFFER_BYTES];
        private long total;

        Capture(InputStream in, long cap) {
            this.in = in;
            this.cap = cap;
            this.kept = new ByteArrayOutputStream((int) Math.min(cap, INITIAL_CAPTURE_BYTES));
        }

        /** Reads what is there, up to one buffer. False when there was nothing. */
        boolean step() throws IOException {
            int ready = in.available();
            if (ready <= 0) {
                return false;
            }
            int count = in.read(buffer, 0, Math.min(ready, buffer.length));
            if (count <= 0) {
                return false;
            }
            int keep = (int) Math.max(0, Math.min(count, cap - kept.size()));
            kept.write(buffer, 0, keep);
            total += count;
            return true;
        }

        boolean passedTheCap() {
            return total > cap;
        }

        boolean cut() {
            return total > kept.size();
        }

        byte[] bytes() {
            return kept.toByteArray();
        }
    }
}
