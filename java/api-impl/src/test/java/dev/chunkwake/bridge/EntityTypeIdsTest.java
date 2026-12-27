package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;

import net.minecraft.world.entity.EntityType;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

class EntityTypeIdsTest {
    @BeforeAll
    static void registries() {
        RegistriesTest.vanillaSourceIfPresent();
    }

    /** Номера сверены с реестром 26.4.1 (отчёт ванильного генератора данных). */
    @Test
    void networkIdsFollowTheRegistry() {
        assertEquals(5, new EntityType<>("minecraft:armor_stand").getProtocolId());
        assertEquals(15, new EntityType<>("minecraft:block_display").getProtocolId());
        assertEquals(74, new EntityType<>("minecraft:item").getProtocolId());
        assertEquals(75, new EntityType<>("minecraft:item_display").getProtocolId());
        assertEquals(103, new EntityType<>("minecraft:pig").getProtocolId());
        assertEquals(137, new EntityType<>("minecraft:text_display").getProtocolId());
    }

    /** {@code Attributes}: держатели с ключом реестра, умолчанием и границами. */
    @Test
    void attributeHoldersCarryKeysAndRanges() {
        var health = net.minecraft.world.entity.ai.attributes.Attributes.MAX_HEALTH;
        assertEquals("max_health", health.unwrapKey().orElseThrow().location().getPath());
        assertEquals(20.0, health.value().getDefaultValue());
        assertEquals(1.0, health.value().sanitizeValue(-5));
        assertEquals(health.value(), net.minecraft.core.registries.BuiltInRegistries.ATTRIBUTE
                .getValue(net.minecraft.resources.Identifier.parse("minecraft:max_health")));
    }
}
