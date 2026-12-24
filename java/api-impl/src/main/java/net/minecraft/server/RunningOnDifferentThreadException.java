package net.minecraft.server;

/** NMS {@code RunningOnDifferentThreadException}: пакет переложен на главный поток. */
public final class RunningOnDifferentThreadException extends RuntimeException {
    public static final RunningOnDifferentThreadException RUNNING_ON_DIFFERENT_THREAD =
            new RunningOnDifferentThreadException();

    private RunningOnDifferentThreadException() {
        super(null, null, false, false);
    }
}
