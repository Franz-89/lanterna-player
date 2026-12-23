# 3D model test fixtures

Small texture files for the tests of `core/src/model3d/texture/`. Nothing here is executed;
the tests only decode the files.

## WebP

`lossy.webp`, `lossy-alpha.webp`, `lossless-alpha.webp` and `animated.webp` are small 16 x 16 pictures
made for these tests with Pillow's WebP writer. They are
original work of this project and carry no third-party licence.

## KTX2

Both files are byte-for-byte copies (no change was made) of textures of the Khronos
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets) repository.

### `uastc-zstd-1024.ktx2`

- Source: `Models/FlightHelmet/glTF-KTX-BasisU/FlightHelmet_Materials_LensesMat_Normal.ktx2`
  (UASTC, zstd supercompression, 1024 x 1024, a normal map).
- Model: Flight Helmet, (c) 2018, "Gary Hsu for Conversion from Maya" (the credit of the model's
  README).
- Licence: [CC0-1.0](https://creativecommons.org/publicdomain/zero/1.0/legalcode) for the files of
  the model (see
  [LICENSE.md](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/Models/FlightHelmet/LICENSE.md)).

### `etc1s-128.ktx2`

- Source: `Models/CarConcept/glTF-KTX-BasisU-Draco/Dot_C.ktx2` (ETC1S with BasisLZ, 128 x 128,
  greys).
- Model: Car Concept, (c) 2024 Darmstadt Graphics Group GmbH, model and textures by Eric
  Chadwick.
- Licence: [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/legalcode) (see
  [LICENSE.md](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/Models/CarConcept/LICENSE.md)).
  The attribution above is what the licence asks for; the file is not changed.
