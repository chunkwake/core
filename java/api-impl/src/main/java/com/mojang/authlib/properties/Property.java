package com.mojang.authlib.properties;

/** Минимальный authlib {@code Property} (textures/value/signature). */
public class Property {
    private final String name;
    private final String value;
    private final String signature;

    public Property(String name, String value) {
        this(name, value, null);
    }

    public Property(String name, String value, String signature) {
        this.name = name;
        this.value = value;
        this.signature = signature;
    }

    public String getName() { return this.name; }
    public String getValue() { return this.value; }
    public String getSignature() { return this.signature; }

    /** Record-аксессоры authlib 1.21.9+ (NBT-API 2.16.x). */
    public String name() { return this.name; }
    public String value() { return this.value; }
    public String signature() { return this.signature; }

    public boolean hasSignature() { return this.signature != null; }

    @Override
    public boolean equals(Object other) {
        if (this == other) {
            return true;
        }
        if (!(other instanceof Property property)) {
            return false;
        }
        return java.util.Objects.equals(this.name, property.name)
                && java.util.Objects.equals(this.value, property.value)
                && java.util.Objects.equals(this.signature, property.signature);
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.name, this.value, this.signature);
    }
}
