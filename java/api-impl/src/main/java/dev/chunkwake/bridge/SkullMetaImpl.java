package dev.chunkwake.bridge;

import com.destroystokyo.paper.profile.PlayerProfile;
import com.destroystokyo.paper.profile.ProfileProperty;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import java.util.Map;
import java.util.UUID;
import net.minecraft.world.item.component.ResolvableProfile;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.OfflinePlayer;
import org.bukkit.inventory.meta.SkullMeta;

/**
 * {@link SkullMeta}. Поле {@code profile} объявлено отдельно: EconomyShopGUI
 * читает и подменяет в нём {@code GameProfile} рефлексией, поэтому перед
 * записью предмета подмена переносится в компоненты ({@link #flush}).
 */
@SuppressWarnings("deprecation")
@org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
final class SkullMetaImpl extends ItemMetaImpl implements SkullMeta {
    /** Поле, которое ищет EconomyShopGUI ({@code SkullUtil}). */
    public ResolvableProfile profile;
    /** Что лежало в поле после нашей записи: другое — подменил плагин. */
    private com.mojang.authlib.GameProfile synced;

    SkullMetaImpl(Material type, StackImpl.Data data) {
        super(type, data);
        load();
    }

    private void load() {
        JsonObject j = has("profile") ? get("profile").getAsJsonObject() : new JsonObject();
        UUID id = j.has("id") ? uuid(j.getAsJsonArray("id")) : null;
        synced = new com.mojang.authlib.GameProfile(id, j.has("name") ? j.get("name").getAsString() : null);
        if (j.has("properties")) {
            for (JsonElement e : j.getAsJsonArray("properties")) {
                JsonObject p = e.getAsJsonObject();
                String name = p.get("name").getAsString();
                synced.getProperties().put(name, new com.mojang.authlib.properties.Property(name,
                        p.get("value").getAsString(), p.has("signature") ? p.get("signature").getAsString() : null));
            }
        }
        profile = new ResolvableProfile(synced);
    }

    @Override void flush() {
        com.mojang.authlib.GameProfile current = profile == null ? null : profile.profile;
        if (current == synced) {
            return;
        }
        if (current == null) {
            data.extra.remove("profile");
        } else {
            JsonArray properties = new JsonArray();
            current.getProperties().values().forEach(p ->
                    properties.add(property(p.name(), p.value(), p.signature())));
            write(current.getId(), current.getName(), properties);
        }
        synced = current;
    }

    private static UUID uuid(JsonArray a) {
        return new UUID((long) a.get(0).getAsInt() << 32 | a.get(1).getAsInt() & 0xffffffffL,
                (long) a.get(2).getAsInt() << 32 | a.get(3).getAsInt() & 0xffffffffL);
    }

    private static JsonObject property(String name, String value, String signature) {
        JsonObject o = new JsonObject();
        o.addProperty("name", name);
        o.addProperty("value", value);
        if (signature != null) {
            o.addProperty("signature", signature);
        }
        return o;
    }

    private void write(UUID id, String name, JsonArray properties) {
        JsonObject j = has("profile") ? get("profile").getAsJsonObject() : new JsonObject();
        j.remove("name");
        j.remove("id");
        j.remove("properties");
        if (name != null) {
            j.addProperty("name", name);
        }
        if (id != null) {
            JsonArray a = new JsonArray();
            a.add((int) (id.getMostSignificantBits() >>> 32));
            a.add((int) id.getMostSignificantBits());
            a.add((int) (id.getLeastSignificantBits() >>> 32));
            a.add((int) id.getLeastSignificantBits());
            j.add("id", a);
        }
        if (!properties.isEmpty()) {
            j.add("properties", properties);
        }
        data.extra.add("profile", j);
    }

    private void profile(UUID id, String name, java.util.Collection<ProfileProperty> properties) {
        JsonArray array = new JsonArray();
        properties.forEach(p -> array.add(property(p.getName(), p.getValue(), p.getSignature())));
        write(id, name, array);
        load();
    }

    private void clearProfile() {
        data.extra.remove("profile");
        load();
    }

    @Override public boolean hasOwner() {
        flush();
        return has("profile");
    }

    @Override public String getOwner() {
        flush();
        return synced.getName();
    }

    @Override public boolean setOwner(String owner) {
        Preconditions(owner);
        if (owner == null) {
            clearProfile();
        } else {
            profile(null, owner, java.util.List.of());
        }
        return true;
    }

    private static void Preconditions(String owner) {
        com.google.common.base.Preconditions.checkArgument(owner == null || owner.length() <= 16,
                "owner name must not be longer than 16 characters");
    }

    @Override public PlayerProfile getPlayerProfile() {
        flush();
        if (!has("profile")) {
            return null;
        }
        ProfileImpl out = new ProfileImpl(synced.getId(), synced.getName());
        synced.getProperties().values().forEach(p ->
                out.setProperty(new ProfileProperty(p.name(), p.value(), p.signature())));
        return out;
    }

    @Override public void setPlayerProfile(PlayerProfile value) {
        if (value == null) {
            clearProfile();
        } else {
            profile(value.getId(), value.getName(), value.getProperties());
        }
    }

    @Override public org.bukkit.profile.PlayerProfile getOwnerProfile() {
        return getPlayerProfile();
    }

    @Override public void setOwnerProfile(org.bukkit.profile.PlayerProfile value) {
        Preconditions(value == null ? null : value.getName());
        setPlayerProfile((PlayerProfile) value);
    }

    @Override public OfflinePlayer getOwningPlayer() {
        flush();
        if (!has("profile")) {
            return null;
        }
        if (synced.getId() != null) {
            return org.bukkit.Bukkit.getOfflinePlayer(synced.getId());
        }
        return synced.getName() == null ? null : org.bukkit.Bukkit.getOfflinePlayer(synced.getName());
    }

    @Override public boolean setOwningPlayer(OfflinePlayer player) {
        if (player == null) {
            clearProfile();
        } else if (player instanceof org.bukkit.entity.Player online && online.getPlayerProfile() != null) {
            setPlayerProfile(online.getPlayerProfile());
        } else {
            profile(player.getUniqueId(), player.getName(), java.util.List.of());
        }
        return true;
    }

    @Override public void setNoteBlockSound(NamespacedKey sound) {
        set("note_block_sound", sound);
    }

    @Override public NamespacedKey getNoteBlockSound() {
        return has("note_block_sound") ? NamespacedKey.fromString(get("note_block_sound").getAsString()) : null;
    }

    @Override String metaType() {
        return "SKULL";
    }

    @Override void serializeKind(Map<String, Object> out) {
        if (hasOwner()) {
            out.put("skull-owner", getPlayerProfile());
        }
        if (getNoteBlockSound() != null) {
            out.put("note_block_sound", getNoteBlockSound().toString());
        }
    }

    @Override void deserializeKind(Map<String, Object> map) {
        Object owner = map.get("skull-owner");
        if (owner instanceof PlayerProfile p) {
            setPlayerProfile(p);
        } else if (owner instanceof String name) {
            setOwner(name);
        }
        if (map.get("note_block_sound") instanceof String sound) {
            setNoteBlockSound(NamespacedKey.fromString(sound));
        }
    }

    @Override public SkullMetaImpl clone() {
        flush();
        return (SkullMetaImpl) super.clone();
    }
}
