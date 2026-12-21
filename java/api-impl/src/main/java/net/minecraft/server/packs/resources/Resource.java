package net.minecraft.server.packs.resources;

/** NMS {@code Resource}. */
public class Resource {
    public Resource() {
    }

    public java.io.InputStream open() {
        return java.io.InputStream.nullInputStream();
    }

    /** {@code Resource.openAsReader()} (CraftEngine). */
    public java.io.BufferedReader openAsReader() {
        return new java.io.BufferedReader(new java.io.StringReader(""));
    }

    public String openAsString() throws java.io.IOException {
        return "";
    }
}
