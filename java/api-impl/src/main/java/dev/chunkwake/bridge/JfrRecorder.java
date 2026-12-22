package dev.chunkwake.bridge;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Instant;
import java.time.ZoneId;
import java.time.format.DateTimeFormatter;
import java.time.format.DateTimeFormatterBuilder;
import java.util.Locale;
import java.util.logging.Level;
import java.util.logging.Logger;
import jdk.jfr.Configuration;
import jdk.jfr.FlightRecorder;
import jdk.jfr.Recording;

/**
 * Запись Java Flight Recorder для {@code /jfr}: файлы
 * {@code debug/server-<дата>.jfr} в каталоге сервера, как у ванилы.
 */
final class JfrRecorder {
    private static final Logger LOGGER = Logger.getLogger("Chunkwake");
    private static final DateTimeFormatter DATE_TIME_FORMATTER = new DateTimeFormatterBuilder()
            .appendPattern("yyyy-MM-dd-HHmmss")
            .toFormatter(Locale.ROOT)
            .withZone(ZoneId.systemDefault());

    private static Recording recording;

    private JfrRecorder() {}

    /** Запускает запись; {@code false} — JFR недоступен или уже идёт запись. */
    static synchronized boolean start() {
        if (recording != null || !FlightRecorder.isAvailable()) {
            return false;
        }
        try {
            Configuration configuration = Configuration.getConfiguration("default");
            String timestamp = DATE_TIME_FORMATTER.format(Instant.now());
            Path path = Path.of("debug", "server-" + timestamp + ".jfr");
            Files.createDirectories(path.getParent());
            Recording started = new Recording(configuration);
            started.setName("Chunkwake Server");
            started.setDestination(path);
            started.start();
            recording = started;
            LOGGER.info("Started flight recorder profiling: " + path);
            return true;
        } catch (Throwable error) {
            LOGGER.log(Level.WARNING, "Failed to start JFR profiling", error);
            return false;
        }
    }

    /**
     * Останавливает запись и возвращает путь к файлу относительно каталога
     * сервера. {@code null} — запись не была запущена.
     */
    static synchronized String stop() throws IOException {
        Recording active = recording;
        if (active == null) {
            return null;
        }
        recording = null;
        Path path = active.getDestination();
        try {
            active.stop();
        } finally {
            active.close();
        }
        if (path == null) {
            throw new IOException("JFR recording has no destination");
        }
        Path absolute = path.toAbsolutePath().normalize();
        Path base = Path.of(".").toAbsolutePath().normalize();
        String shown = base.relativize(absolute).toString();
        LOGGER.info("Stopped flight recorder profiling: " + shown);
        return shown;
    }
}
