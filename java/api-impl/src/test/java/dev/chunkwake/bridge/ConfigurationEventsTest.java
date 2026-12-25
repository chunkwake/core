package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import java.net.URI;
import net.kyori.adventure.text.Component;
import org.bukkit.ServerLinks;
import org.junit.jupiter.api.Test;

/** Ссылки сервера и разбор ответа диалога фазы configuration. */
class ConfigurationEventsTest {

    @Test
    void linksRoundTripThroughPacketLines() {
        Links links = Links.local("t 0 https://a.example/bugs");
        assertEquals(ServerLinks.Type.REPORT_BUG, links.getLinks().get(0).getType());
        links.addLink(Component.text("Наш сайт"), URI.create("https://b.example"));
        links.setLink(ServerLinks.Type.REPORT_BUG, URI.create("https://c.example"));

        var copy = Links.local(links.lines()).getLinks();
        assertEquals(2, copy.size());
        assertEquals(Component.text("Наш сайт"), copy.get(0).displayName());
        assertNull(copy.get(0).getType());
        assertEquals(URI.create("https://c.example"), copy.get(1).getUrl());
    }

    @Test
    void dialogAnswerFields() {
        var fields = Snbt.fields("{\"agree\":1b,\"name\":\"a, \\\"b\\\"\",\"n\":{\"x\":1},\"v\":2.5f}");
        assertEquals(1f, Snbt.number(fields.get("agree")));
        assertEquals("a, \"b\"", Snbt.text(fields.get("name")));
        assertEquals(2.5f, Snbt.number(fields.get("v")));
        assertNull(Snbt.text(fields.get("v")));
        assertNull(Snbt.number(fields.get("name")));
    }
}
