package net.minecraft.world.level.storage;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import java.util.logging.Level;
import java.util.logging.Logger;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.Tag;
import net.minecraft.resources.Identifier;
import net.minecraft.world.level.saveddata.SavedData;
import net.minecraft.world.level.saveddata.SavedDataType;

/**
 * NMS {@code SavedDataStorage}: данные плагинов в {@code data/} мира, файл на
 * тип, в формате ванили ({@code data} + {@code DataVersion}, gzip).
 */
public class SavedDataStorage implements AutoCloseable {
    private static final Logger LOGGER = Logger.getLogger("Chunkwake");

    private final Map<SavedDataType<?>, Optional<SavedData>> cache = new HashMap<>();
    private final Path folder;
    private CompletableFuture<?> pending = CompletableFuture.completedFuture(null);

    public SavedDataStorage(Path folder) {
        this.folder = folder;
    }

    private Path file(Identifier id) {
        Path path = this.folder.resolve(id.getNamespace()).resolve(id.getPath() + ".dat").normalize();
        if (!path.startsWith(this.folder.normalize())) {
            throw new IllegalArgumentException("Saved data outside of the data directory: " + path);
        }
        return path;
    }

    public <T extends SavedData> T computeIfAbsent(SavedDataType<T> type) {
        T known = this.get(type);
        if (known != null) {
            return known;
        }
        T created = type.constructor().get();
        this.set(type, created);
        return created;
    }

    @SuppressWarnings("unchecked")
    public synchronized <T extends SavedData> T get(SavedDataType<T> type) {
        Optional<SavedData> known = this.cache.get(type);
        if (known == null) {
            known = Optional.ofNullable(this.read(type));
            this.cache.put(type, known);
        }
        return (T) known.orElse(null);
    }

    public synchronized <T extends SavedData> void set(SavedDataType<T> type, T data) {
        this.cache.put(type, Optional.of(data));
        data.setDirty();
    }

    private <T extends SavedData> T read(SavedDataType<T> type) {
        Path path = this.file(type.id());
        if (!Files.exists(path)) {
            return null;
        }
        try (InputStream in = Files.newInputStream(path)) {
            CompoundTag tag = NbtIo.readCompressed(in, NbtAccounter.unlimitedHeap());
            return type.codec().parse(NbtOps.INSTANCE, tag.get("data"))
                    .resultOrPartial(error -> LOGGER.severe("Failed to parse saved data " + type + ": " + error))
                    .orElse(null);
        } catch (Exception e) {
            LOGGER.log(Level.SEVERE, "Error loading saved data " + type, e);
            return null;
        }
    }

    /** Кодирует изменённое сразу, пишет на диск в фоне. */
    public synchronized CompletableFuture<?> scheduleSave() {
        Map<Path, CompoundTag> dirty = new HashMap<>();
        this.cache.forEach((type, known) -> known.filter(SavedData::isDirty).ifPresent(data -> {
            data.setDirty(false);
            try {
                dirty.put(this.file(type.id()), encode(type, data));
            } catch (RuntimeException e) {
                LOGGER.log(Level.SEVERE, "Could not encode saved data " + type, e);
            }
        }));
        if (!dirty.isEmpty()) {
            this.pending = this.pending.thenRunAsync(() -> dirty.forEach(SavedDataStorage::write));
        }
        return this.pending;
    }

    @SuppressWarnings("unchecked")
    private static <T extends SavedData> CompoundTag encode(SavedDataType<T> type, SavedData data) {
        Tag body = type.codec().encodeStart(NbtOps.INSTANCE, (T) data)
                .getOrThrow(error -> new IllegalStateException(error));
        CompoundTag tag = new CompoundTag();
        tag.put("data", body);
        tag.putInt("DataVersion", SharedConstants.WORLD_VERSION);
        return tag;
    }

    private static void write(Path path, CompoundTag tag) {
        try {
            Files.createDirectories(path.getParent());
            try (OutputStream out = Files.newOutputStream(path)) {
                NbtIo.writeCompressed(tag, out);
            }
        } catch (IOException e) {
            LOGGER.log(Level.SEVERE, "Could not save data to " + path, e);
        }
    }

    public void saveAndJoin() {
        this.scheduleSave().join();
    }

    @Override
    public void close() {
        this.saveAndJoin();
    }
}
