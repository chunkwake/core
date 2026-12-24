package net.minecraft.world.level.saveddata;

public record SavedDataType<T extends SavedData>(net.minecraft.resources.Identifier id,
        java.util.function.Supplier<T> constructor, com.mojang.serialization.Codec<T> codec,
        net.minecraft.util.datafix.DataFixTypes dataFixType) {
}
