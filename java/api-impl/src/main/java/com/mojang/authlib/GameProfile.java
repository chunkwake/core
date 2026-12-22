package com.mojang.authlib;

import com.mojang.authlib.properties.PropertyMap;
import java.util.UUID;

/** Минимальный authlib {@code GameProfile} для NMS-совместимости. */
public class GameProfile {
    private final UUID id;
    private final String name;
    private final PropertyMap properties;

    public GameProfile(UUID id, String name) {
        this(id, name, new PropertyMap(com.google.common.collect.ArrayListMultimap.create()));
    }

    public GameProfile(UUID id, String name, PropertyMap properties) {
        this.id = id;
        this.name = name;
        this.properties = properties;
    }

    public UUID getId() { return this.id; }
    public String getName() { return this.name; }
    public PropertyMap getProperties() { return this.properties; }

    /** Record-аксессоры authlib 1.21.9+ (NBT-API 2.16.x). */
    public UUID id() { return this.id; }
    public String name() { return this.name; }
    public PropertyMap properties() { return this.properties; }

    @Override
    public boolean equals(Object other) {
        if (this == other) {
            return true;
        }
        if (!(other instanceof GameProfile profile)) {
            return false;
        }
        return java.util.Objects.equals(this.id, profile.id)
                && java.util.Objects.equals(this.name, profile.name)
                && java.util.Objects.equals(this.properties, profile.properties);
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.id, this.name, this.properties);
    }

    @Override
    public String toString() {
        return "GameProfile[id=" + this.id + ", name=" + this.name
                + ", properties=" + this.properties + "]";
    }
}
