package dev.framebind.gradle;

final class CargoRun {
    static final Duration TIMEOUT = Duration.ofMinutes(30);
    static final long MAX_OUTPUT_BYTES = 16L * 1024 * 1024;
    static final int MAX_ERROR_LINE = 300;
    static final Limits LIMITS =
            new Limits(TIMEOUT, MAX_OUTPUT_BYTES);
}
