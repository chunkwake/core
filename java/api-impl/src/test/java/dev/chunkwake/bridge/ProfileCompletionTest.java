package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertNotSame;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.destroystokyo.paper.profile.PlayerProfile;
import com.destroystokyo.paper.profile.ProfileProperty;
import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpServer;
import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.util.Iterator;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

/** Завершение профиля через локальный HTTP-сервер вместо Mojang. */
class ProfileCompletionTest {
    private HttpServer server;
    private String base;
    private String oldSession;
    private String oldNameApi;
    private Boolean oldOverride;
    private ChunkwakeServer oldServer;
    private final AtomicReference<String> sessionBody = new AtomicReference<>();
    private final AtomicInteger sessionCalls = new AtomicInteger();
    private final AtomicInteger nameCalls = new AtomicInteger();

    @BeforeEach
    void start() throws IOException {
        oldSession = ProfileSession.sessionServer;
        oldNameApi = ProfileSession.nameApi;
        oldOverride = ProfileImpl.onlineModeOverride;
        oldServer = Bridge.server;
        Bridge.server = null;
        server = HttpServer.create(new InetSocketAddress(InetAddress.getLoopbackAddress(), 0), 0);
        server.createContext("/", this::handle);
        server.start();
        base = "http://127.0.0.1:" + server.getAddress().getPort();
        ProfileSession.sessionServer = base;
        ProfileSession.nameApi = base;
    }

    @AfterEach
    void stop() {
        ProfileSession.sessionServer = oldSession;
        ProfileSession.nameApi = oldNameApi;
        ProfileImpl.onlineModeOverride = oldOverride;
        Bridge.server = oldServer;
        server.stop(0);
    }

    private void handle(HttpExchange exchange) throws IOException {
        String path = exchange.getRequestURI().getPath();
        String profilePrefix = "/session/minecraft/profile/";
        String namePrefix = "/users/profiles/minecraft/";
        if (path.startsWith(profilePrefix)) {
            sessionCalls.incrementAndGet();
            String id = path.substring(profilePrefix.length());
            String body = sessionBody.get();
            if (!ProfileFixtures.ID_HEX.equalsIgnoreCase(id) || body == null) {
                send(exchange, 204, "");
            } else {
                send(exchange, 200, body);
            }
            return;
        }
        if (path.startsWith(namePrefix)) {
            nameCalls.incrementAndGet();
            String name = path.substring(namePrefix.length());
            if (ProfileFixtures.NAME.equalsIgnoreCase(name)) {
                send(exchange, 200, "{\"id\":\"" + ProfileFixtures.ID_HEX
                        + "\",\"name\":\"" + ProfileFixtures.NAME + "\"}");
            } else {
                send(exchange, 404, "");
            }
            return;
        }
        send(exchange, 404, "");
    }

    private static void send(HttpExchange exchange, int status, String body) throws IOException {
        byte[] data = body.getBytes(StandardCharsets.UTF_8);
        exchange.sendResponseHeaders(status, status == 204 ? -1 : data.length);
        if (status != 204) {
            exchange.getResponseBody().write(data);
        }
        exchange.close();
    }

    @Test
    void propertiesViewIsMutableAndLimited() throws Exception {
        ProfileImpl profile = new ProfileImpl(ProfileFixtures.ID, ProfileFixtures.NAME);
        assertTrue(profile.getProperties().add(new ProfileProperty("a", "1")));
        assertTrue(profile.hasProperty("a"));
        assertTrue(profile.getProperties().contains(new ProfileProperty("a", "other")));
        assertTrue(profile.getProperties().removeIf(p -> p.getName().equals("a")));
        assertFalse(profile.hasProperty("a"));

        profile.getProperties().add(new ProfileProperty(
                "textures", ProfileFixtures.TEXTURES_VALUE, ProfileFixtures.TEXTURES_SIGNATURE));
        assertTrue(profile.getTextures().isSigned());
        Iterator<ProfileProperty> it = profile.getProperties().iterator();
        while (it.hasNext()) {
            if ("textures".equals(it.next().getName())) {
                it.remove();
            }
        }
        assertFalse(profile.hasProperty("textures"));
        assertTrue(profile.getTextures().isEmpty());

        for (int i = 0; i < 16; i++) {
            profile.setProperty(new ProfileProperty("k" + i, "v" + i));
        }
        assertEquals(16, profile.getProperties().size());
        assertThrows(IllegalArgumentException.class,
                () -> profile.setProperty(new ProfileProperty("k16", "v")));
        profile.setProperty(new ProfileProperty("k0", "replaced"));
        assertEquals("replaced", profile.getProperties().stream()
                .filter(p -> p.getName().equals("k0")).findFirst().orElseThrow().getValue());
        profile.getProperties().clear();
        assertTrue(profile.getProperties().isEmpty());
    }

    @Test
    void offlineCacheComputesOfflineUuidWithoutNetwork() throws Exception {
        ProfileImpl.onlineModeOverride = false;
        ProfileImpl profile = new ProfileImpl(null, "Steve");
        assertFalse(profile.isComplete());
        assertTrue(profile.completeFromCache());
        assertTrue(profile.isComplete());
        assertEquals(UUID.nameUUIDFromBytes(
                        ("OfflinePlayer:Steve").getBytes(StandardCharsets.UTF_8)),
                profile.getId());
        assertEquals("Steve", profile.getName());
        assertEquals(0, sessionCalls.get());
        assertEquals(0, nameCalls.get());
        // В offline-mode textures не запрашиваются, complete() тоже успешен.
        assertTrue(profile.complete(true));
        assertEquals(0, sessionCalls.get());
    }

    @Test
    void cacheDoesNotUseNetworkInOnlineMode() throws Exception {
        ProfileImpl.onlineModeOverride = true;
        assertFalse(new ProfileImpl(null, "Steve").completeFromCache(true, true));
        assertFalse(new ProfileImpl(null, "Steve").completeFromCache(false, true));
        assertEquals(0, sessionCalls.get());
        assertEquals(0, nameCalls.get());
    }

    @Test
    void completeFetchesProfileById() {
        sessionBody.set(ProfileFixtures.profileJson(
                ProfileFixtures.TEXTURES_VALUE, ProfileFixtures.TEXTURES_SIGNATURE));
        ProfileImpl profile = new ProfileImpl(ProfileFixtures.ID, null);
        assertTrue(profile.complete(true, true));
        assertEquals(ProfileFixtures.ID, profile.getId());
        assertEquals(ProfileFixtures.NAME, profile.getName());
        ProfileProperty textures = profile.getProperties().stream()
                .filter(p -> p.getName().equals("textures")).findFirst().orElseThrow();
        assertEquals(ProfileFixtures.TEXTURES_VALUE, textures.getValue());
        assertEquals(ProfileFixtures.TEXTURES_SIGNATURE, textures.getSignature());
        assertTrue(profile.getTextures().isSigned());
        assertEquals(1, sessionCalls.get());
        assertEquals(0, nameCalls.get());
    }

    @Test
    void completeByNameLooksUpNameThenProfile() {
        sessionBody.set(ProfileFixtures.profileJson(
                ProfileFixtures.TEXTURES_VALUE, ProfileFixtures.TEXTURES_SIGNATURE));
        ProfileImpl profile = new ProfileImpl(null, ProfileFixtures.NAME);
        assertTrue(profile.complete(true, true));
        assertEquals(ProfileFixtures.ID, profile.getId());
        assertEquals(ProfileFixtures.NAME, profile.getName());
        assertTrue(profile.hasProperty("textures"));
        assertTrue(profile.getTextures().isSigned());
        assertEquals(1, nameCalls.get());
        assertEquals(1, sessionCalls.get());
    }

    @Test
    void completeWithoutTexturesDoesNotRequireTexturesProperty() {
        sessionBody.set("{\"id\":\"" + ProfileFixtures.ID_HEX + "\",\"name\":\""
                + ProfileFixtures.NAME + "\",\"properties\":[]}");
        ProfileImpl profile = new ProfileImpl(ProfileFixtures.ID, null);
        assertTrue(profile.complete(false, true));
        assertEquals(ProfileFixtures.NAME, profile.getName());
        assertFalse(profile.hasProperty("textures"));
        assertFalse(profile.complete(true, true));
        assertEquals(2, sessionCalls.get());
        assertFalse(profile.hasProperty("textures"));
    }

    @Test
    void failedLookupLeavesProfileUnchanged() {
        sessionBody.set(null);
        ProfileImpl profile = new ProfileImpl(ProfileFixtures.ID, null);
        profile.setProperty(new ProfileProperty("keep", "1"));
        assertFalse(profile.complete(true, true));
        assertNull(profile.getName());
        assertTrue(profile.hasProperty("keep"));

        ProfileImpl unknown = new ProfileImpl(null, "NoSuchPlayer");
        assertFalse(unknown.complete(true, true));
        assertFalse(unknown.isComplete());
        assertEquals(1, nameCalls.get());
    }

    @Test
    void updateRefreshesCopyWithoutChangingOriginal() {
        ProfileImpl.onlineModeOverride = true;
        sessionBody.set(ProfileFixtures.profileJson(
                ProfileFixtures.TEXTURES_VALUE, ProfileFixtures.TEXTURES_SIGNATURE));
        ProfileImpl original = new ProfileImpl(ProfileFixtures.ID, ProfileFixtures.NAME);
        assertTrue(original.complete(true, true));
        assertTrue(original.getTextures().isSigned());

        String newValue = "bmV3LXRleHR1cmVz";
        sessionBody.set(ProfileFixtures.profileJson(newValue, null));
        PlayerProfile updated = original.update().join();
        assertNotSame(original, updated);
        assertNotEquals(original, updated);
        assertEquals(ProfileFixtures.NAME, updated.getName());
        ProfileProperty prop = updated.getProperties().stream()
                .filter(p -> p.getName().equals("textures")).findFirst().orElseThrow();
        assertEquals(newValue, prop.getValue());
        assertNull(prop.getSignature());
        assertFalse(updated.getTextures().isSigned());
        ProfileProperty oldProp = original.getProperties().stream()
                .filter(p -> p.getName().equals("textures")).findFirst().orElseThrow();
        assertEquals(ProfileFixtures.TEXTURES_VALUE, oldProp.getValue());
        assertEquals(ProfileFixtures.TEXTURES_SIGNATURE, oldProp.getSignature());

        sessionBody.set(null);
        PlayerProfile unchanged = original.update().join();
        assertNotSame(original, unchanged);
        assertEquals(original, unchanged);
    }

    @Test
    void serializeIncludesProperties() {
        ProfileImpl profile = new ProfileImpl(ProfileFixtures.ID, ProfileFixtures.NAME);
        profile.setProperty(new ProfileProperty(
                "textures", ProfileFixtures.TEXTURES_VALUE, ProfileFixtures.TEXTURES_SIGNATURE));
        var map = profile.serialize();
        assertEquals(ProfileFixtures.ID.toString(), map.get("uniqueId"));
        assertEquals(ProfileFixtures.NAME, map.get("name"));
        assertTrue(map.get("properties") instanceof java.util.List<?>);
    }
}
