// swift-tools-version: 6.2
import PackageDescription

let mlxProducts: [Target.Dependency] = [
    .product(name: "MLX", package: "mlx-swift"),
    .product(name: "MLXFast", package: "mlx-swift"),
    .product(name: "MLXNN", package: "mlx-swift"),
    .product(name: "MLXRandom", package: "mlx-swift"),
]

let package = Package(
    name: "MacPrograms",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "DocumentTranslation", targets: ["DocumentTranslation"]),
        // Runs the local model.
        .executable(name: "translate-text", targets: ["translate-text"]),
        // The Mac's own text recognition for pages that are pictures.
        .executable(name: "recognise-text", targets: ["recognise-text"]),
    ],
    dependencies: [
        .package(url: "https://github.com/ml-explore/mlx-swift", exact: "0.31.4"),
        .package(url: "https://github.com/apple/swift-argument-parser", exact: "1.8.2"),
    ],
    targets: [
        .target(name: "DocumentTranslation", dependencies: mlxProducts),
        .executableTarget(
            name: "translate-text",
            dependencies: [
                "DocumentTranslation",
                .product(name: "ArgumentParser", package: "swift-argument-parser"),
                .product(name: "MLX", package: "mlx-swift"),
            ]
        ),
        .testTarget(name: "DocumentTranslationTests", dependencies: ["DocumentTranslation", "translate-text"] + mlxProducts),
        .executableTarget(
            name: "recognise-text",
            dependencies: [.product(name: "ArgumentParser", package: "swift-argument-parser")]
        ),
        .testTarget(name: "RecogniseTextTests", dependencies: ["recognise-text"]),
    ],
    swiftLanguageModes: [.v6]
)
