package dev.chunkwake.bridge;

import com.destroystokyo.paper.SkinParts;
import io.papermc.paper.datacomponent.item.ResolvableProfile;
import java.util.ArrayList;
import java.util.List;
import net.kyori.adventure.text.Component;
import org.bukkit.inventory.MainHand;

/** {@code CraftMannequin}: ключи — как в {@code Mannequin.addAdditionalSaveData}. */
final class MannequinFacet extends Facet {
    /** {@code PlayerModelPart} по битам маски. */
    private static final List<String> LAYERS = List.of(
            "cape", "jacket", "left_sleeve", "right_sleeve", "left_pants_leg", "right_pants_leg", "hat");

    MannequinFacet(Ctx c) {
        super(c);
    }

    private static <T> T need(T value, String what) {
        if (value == null) {
            throw new IllegalArgumentException(what + " cannot be null");
        }
        return value;
    }

    public ResolvableProfile getProfile() {
        return ComponentCodec.profile(ItemNbtCodec.valueToTag(nbt.compound("profile")));
    }

    public void setProfile(ResolvableProfile profile) {
        nbt.write("profile", ItemNbtCodec.tagToValue(ComponentCodec.profile(need(profile, "profile"))));
    }

    public SkinParts.Mutable getSkinParts() {
        int raw = 0x7F;
        for (Object hidden : nbt.list("hidden_layers")) {
            raw &= ~(1 << LAYERS.indexOf(String.valueOf(hidden)));
        }
        return new ApiBridge.SkinPartsImpl(raw);
    }

    public void setSkinParts(SkinParts parts) {
        int raw = need(parts, "parts").getRaw();
        List<Object> hidden = new ArrayList<>();
        for (int i = 0; i < LAYERS.size(); i++) {
            if ((raw & 1 << i) == 0) {
                hidden.add(LAYERS.get(i));
            }
        }
        nbt.write("hidden_layers", hidden);
    }

    public boolean isImmovable() { return nbt.bool("immovable"); }

    public void setImmovable(boolean immovable) { nbt.write("immovable", immovable); }

    public Component getDescription() {
        if (nbt.bool("hide_description")) {
            return null;
        }
        Object text = nbt.read().get("description");
        return text == null ? Component.translatable("entity.minecraft.mannequin.label")
                : ItemNbtCodec.tagToComponent(ItemNbtCodec.valueToTag(text));
    }

    public void setDescription(Component description) {
        if (description == null) {
            nbt.write("hide_description", true);
        } else {
            nbt.write("description", ItemNbtCodec.tagToValue(ItemNbtCodec.componentToTag(description)),
                    "hide_description", false);
        }
    }

    public MainHand getMainHand() {
        return nbt.s("main_hand").equals("left") ? MainHand.LEFT : MainHand.RIGHT;
    }

    public void setMainHand(MainHand hand) {
        nbt.write("main_hand", need(hand, "hand") == MainHand.LEFT ? "left" : "right");
    }
}
