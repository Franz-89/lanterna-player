//! The layers of a model's look that can be switched on and off: what a file carries besides its
//! shape, and what the viewer draws of it.

/// One layer of the look, in the order everywhere (menus, keys 1 to 5, the shader's switches).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelLayer {
    /// Base colour: textures, base colour factor and vertex colours. Off, the model is neutral clay.
    Color,
    /// Normal and bump maps. Off, the vertex normal.
    Relief,
    /// Metallic and roughness. Off, a rough non-metal.
    Metal,
    /// Emissive colour and texture. Off, nothing glows.
    Glow,
    /// Baked ambient occlusion. Off, the ambient light reaches everywhere.
    Shadows,
}

impl ModelLayer {
    pub const ALL: [ModelLayer; 5] = [
        ModelLayer::Color,
        ModelLayer::Relief,
        ModelLayer::Metal,
        ModelLayer::Glow,
        ModelLayer::Shadows,
    ];

    /// The position in [`ModelLayer::ALL`], also the bit in [`ModelLayers`].
    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn bit(self) -> u8 {
        1 << self as u8
    }

    /// The layer at `index` of [`ModelLayer::ALL`].
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

/// A set of layers: one bit each. The default is no layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModelLayers(u8);

impl ModelLayers {
    pub const ALL: ModelLayers = ModelLayers(0b1_1111);
    pub const NONE: ModelLayers = ModelLayers(0);

    pub const fn only(layer: ModelLayer) -> Self {
        Self(layer.bit())
    }

    pub const fn contains(self, layer: ModelLayer) -> bool {
        self.0 & layer.bit() != 0
    }

    /// True when the two sets have a layer in common.
    pub const fn intersects(self, other: ModelLayers) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn with(self, layer: ModelLayer) -> Self {
        Self(self.0 | layer.bit())
    }

    pub const fn without(self, layer: ModelLayer) -> Self {
        Self(self.0 & !layer.bit())
    }

    /// The layer flipped.
    pub const fn toggled(self, layer: ModelLayer) -> Self {
        Self(self.0 ^ layer.bit())
    }

    pub const fn union(self, other: ModelLayers) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn intersection(self, other: ModelLayers) -> Self {
        Self(self.0 & other.0)
    }

    /// Every layer not in the set.
    pub const fn complement(self) -> Self {
        Self(!self.0 & Self::ALL.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The layers of the set, in the order of [`ModelLayer::ALL`].
    pub fn iter(self) -> impl Iterator<Item = ModelLayer> {
        ModelLayer::ALL
            .into_iter()
            .filter(move |&l| self.contains(l))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_is_its_position_and_its_bit() {
        for (i, layer) in ModelLayer::ALL.into_iter().enumerate() {
            assert_eq!(layer.index(), i);
            assert_eq!(layer.bit(), 1 << i);
            assert_eq!(ModelLayer::from_index(i), Some(layer));
        }
        assert_eq!(ModelLayer::from_index(5), None);
    }

    #[test]
    fn sets_toggle_and_iterate_in_order() {
        let s = ModelLayers::NONE
            .with(ModelLayer::Glow)
            .with(ModelLayer::Color);
        assert_eq!(
            s.iter().collect::<Vec<_>>(),
            [ModelLayer::Color, ModelLayer::Glow]
        );
        assert!(!s.toggled(ModelLayer::Glow).contains(ModelLayer::Glow));
        assert!(s.toggled(ModelLayer::Relief).contains(ModelLayer::Relief));
        assert_eq!(ModelLayers::ALL.iter().count(), 5);
        assert_eq!(ModelLayers::ALL.complement(), ModelLayers::NONE);
        assert_eq!(
            s.complement().union(s),
            ModelLayers::ALL,
            "a set and its complement cover every layer"
        );
        assert!(s.intersects(ModelLayers::only(ModelLayer::Glow)));
        assert!(!s.intersects(ModelLayers::only(ModelLayer::Metal)));
    }
}
