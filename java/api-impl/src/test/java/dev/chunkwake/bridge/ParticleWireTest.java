package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import org.bukkit.Color;
import org.bukkit.Particle;
import org.junit.jupiter.api.Test;

/** Тело сетевых данных частиц (dust/block/item). */
final class ParticleWireTest {
    @Test
    void dustBodyIsArgbAndScale() {
        String body = ParticleWire.body(Particle.DUST,
                new Particle.DustOptions(Color.RED, 1.5F));
        assertEquals("ffff00003fc00000", body);
    }

    @Test
    void simpleParticleHasNoBody() {
        assertEquals("", ParticleWire.body(Particle.FLAME, null));
    }

    @Test
    void complexParticleWithoutDataIsSkipped() {
        assertNull(ParticleWire.body(Particle.DUST, null));
    }

    @Test
    void spellAndGeyserBodiesMatchCodecs() {
        assertEquals("ffff00003fc00000",
                ParticleWire.body(Particle.EFFECT, new Particle.Spell(Color.RED, 1.5F)));
        assertEquals("05", ParticleWire.body(Particle.GEYSER, new Particle.Geyser(5)));
        assertEquals("053f000000", ParticleWire.body(Particle.GEYSER_BASE,
                new Particle.GeyserBase(5, 0.5F)));
        assertEquals(
                "3ff000000000000040000000000000004008000000000000ffff000014",
                ParticleWire.body(Particle.TRAIL,
                        new Particle.Trail(new org.bukkit.Location(null, 1, 2, 3), Color.RED, 20)));
    }

    @Test
    void vibrationBlockDestinationBody() {
        var destination = new org.bukkit.Vibration.Destination.BlockDestination(
                new org.bukkit.Location(null, 1, 2, 3));
        assertEquals("00000000400000300214",
                ParticleWire.body(Particle.VIBRATION,
                        new org.bukkit.Vibration(destination, 20)));
    }

    @Test
    void commandCarriesPerAxisSpeedsAndRandomization() {
        assertEquals(
                "particle minecraft:flame 1.0 2.0 3.0 4 0.1 0.2 0.3 0.4 0.5 0.6 2 1",
                ParticleWire.command(Particle.FLAME, 1.0, 2.0, 3.0, 4,
                        0.1, 0.2, 0.3, 0.4, 0.5, 0.6,
                        Particle.RandomizationType.ALTERNATIVE_WITH_SPEED, null, true));
    }
}
