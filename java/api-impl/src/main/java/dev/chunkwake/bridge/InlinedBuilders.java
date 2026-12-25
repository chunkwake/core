package dev.chunkwake.bridge;

import com.google.gson.JsonObject;
import io.papermc.paper.dialog.Dialog;
import io.papermc.paper.registry.RegistryBuilderFactory;
import io.papermc.paper.registry.data.InlinedRegistryBuilderProvider;
import io.papermc.paper.registry.data.InstrumentRegistryEntry;
import io.papermc.paper.registry.data.TrimMaterialRegistryEntry;
import io.papermc.paper.registry.data.TrimPatternRegistryEntry;
import io.papermc.paper.registry.data.dialog.DialogRegistryEntry;
import java.util.function.Consumer;
import org.bukkit.MusicInstrument;
import org.bukkit.inventory.meta.trim.TrimMaterial;
import org.bukkit.inventory.meta.trim.TrimPattern;

/** {@code InlinedRegistryBuilderProvider}: пока только {@code Dialog.create}. */
public final class InlinedBuilders implements InlinedRegistryBuilderProvider {

    @Override
    @SuppressWarnings("unchecked")
    public Dialog createDialog(Consumer<RegistryBuilderFactory<Dialog, ? extends DialogRegistryEntry.Builder>> value) {
        JsonObject json = new JsonObject();
        value.accept(Stub.of(RegistryBuilderFactory.class, new Object() {
            public Object empty() { return RegistryBuilders.builder("dialog", json); }
        }));
        String missing = RegistryBuilders.missing("dialog", json);
        if (missing != null) {
            throw new IllegalStateException(missing);
        }
        return Dialogs.inline(json.toString());
    }

    @Override
    public MusicInstrument createInstrument(
            Consumer<RegistryBuilderFactory<MusicInstrument, ? extends InstrumentRegistryEntry.Builder>> value) {
        throw new UnsupportedOperationException("inline instrument");
    }

    @Override
    public TrimMaterial createTrimMaterial(
            Consumer<RegistryBuilderFactory<TrimMaterial, ? extends TrimMaterialRegistryEntry.Builder>> value) {
        throw new UnsupportedOperationException("inline trim material");
    }

    @Override
    public TrimPattern createTrimPattern(
            Consumer<RegistryBuilderFactory<TrimPattern, ? extends TrimPatternRegistryEntry.Builder>> value) {
        throw new UnsupportedOperationException("inline trim pattern");
    }
}
