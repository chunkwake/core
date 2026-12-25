package dev.chunkwake.bridge;

import io.papermc.paper.datacomponent.DataComponentType;
import io.papermc.paper.datacomponent.DataComponentTypes;
import org.bukkit.entity.*;

/** {@code Entity.get(DataComponentType)}: компонент — это видовое свойство сущности. */
final class EntityComponents {
    private EntityComponents() {}

    static Object get(Entity e, DataComponentType type) {
        if (type == null) {
            throw new IllegalArgumentException("type cannot be null");
        }
        if (type == DataComponentTypes.CUSTOM_NAME) return e.customName();
        if (e instanceof Villager v) return type == DataComponentTypes.VILLAGER_VARIANT ? v.getVillagerType() : null;
        if (e instanceof ZombieVillager v) {
            return type == DataComponentTypes.VILLAGER_VARIANT ? v.getVillagerType() : null;
        }
        if (e instanceof Wolf w) {
            if (type == DataComponentTypes.WOLF_VARIANT) return w.getVariant();
            if (type == DataComponentTypes.WOLF_SOUND_VARIANT) return w.getSoundVariant();
            return type == DataComponentTypes.WOLF_COLLAR ? w.getCollarColor() : null;
        }
        if (e instanceof Cat cat) {
            if (type == DataComponentTypes.CAT_VARIANT) return cat.getCatType();
            if (type == DataComponentTypes.CAT_SOUND_VARIANT) return cat.getSoundVariant();
            return type == DataComponentTypes.CAT_COLLAR ? cat.getCollarColor() : null;
        }
        if (e instanceof Fox f) return type == DataComponentTypes.FOX_VARIANT ? f.getFoxType() : null;
        if (e instanceof Parrot p) return type == DataComponentTypes.PARROT_VARIANT ? p.getVariant() : null;
        if (e instanceof MushroomCow m) return type == DataComponentTypes.MOOSHROOM_VARIANT ? m.getVariant() : null;
        if (e instanceof Cow cow) {
            if (type == DataComponentTypes.COW_VARIANT) return cow.getVariant();
            return type == DataComponentTypes.COW_SOUND_VARIANT ? cow.getSoundVariant() : null;
        }
        if (e instanceof Pig pig) {
            if (type == DataComponentTypes.PIG_VARIANT) return pig.getVariant();
            return type == DataComponentTypes.PIG_SOUND_VARIANT ? pig.getSoundVariant() : null;
        }
        if (e instanceof Chicken c) {
            if (type == DataComponentTypes.CHICKEN_VARIANT) return c.getVariant();
            return type == DataComponentTypes.CHICKEN_SOUND_VARIANT ? c.getSoundVariant() : null;
        }
        if (e instanceof Frog f) return type == DataComponentTypes.FROG_VARIANT ? f.getVariant() : null;
        if (e instanceof Horse h) return type == DataComponentTypes.HORSE_VARIANT ? h.getColor() : null;
        if (e instanceof Llama l) return type == DataComponentTypes.LLAMA_VARIANT ? l.getColor() : null;
        if (e instanceof Sheep s) return type == DataComponentTypes.SHEEP_COLOR ? s.getColor() : null;
        if (e instanceof Shulker s) return type == DataComponentTypes.SHULKER_COLOR ? s.getColor() : null;
        if (e instanceof Painting p) return type == DataComponentTypes.PAINTING_VARIANT ? p.getArt() : null;
        return null;
    }
}
