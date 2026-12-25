/// What an engine says about itself.
public struct EngineInfo: Sendable, Equatable {
    public enum Location: Sendable, Equatable {
        case local
        case remote
    }

    /// Which target languages the engine handles.
    public enum Languages: Sendable, Equatable {
        /// A fixed list of language codes.
        case fixed([String])
        /// Asked from the operating system while running.
        case queriedAtRuntime
        /// Nobody has told the engine yet; the model catalog decides.
        case notDeclared
    }

    public struct Capabilities: Sendable, Equatable {
        public var structuredOutput: Bool
        /// Largest number of tokens a prompt and its output may take together, when known.
        public var contextTokens: Int?
        public var acceptsInstructionsAndContext: Bool
        /// How the engine expects protected spans to be written, when it has a preference.
        public var placeholderFormat: String?
        /// Requests the engine works on at once.
        public var parallelRequests: Int

        public init(
            structuredOutput: Bool, contextTokens: Int?, acceptsInstructionsAndContext: Bool,
            placeholderFormat: String?, parallelRequests: Int
        ) {
            self.structuredOutput = structuredOutput
            self.contextTokens = contextTokens
            self.acceptsInstructionsAndContext = acceptsInstructionsAndContext
            self.placeholderFormat = placeholderFormat
            self.parallelRequests = parallelRequests
        }
    }

    public var id: String
    public var displayName: String
    public var location: Location
    /// Plain description of the platform and resources the engine needs.
    public var requirements: String
    public var languages: Languages
    public var capabilities: Capabilities
    /// Changes whenever the engine or its model would translate the same request differently: stored
    /// translations are only reused for the same version.
    public var version: String

    public init(
        id: String, displayName: String, location: Location, requirements: String,
        languages: Languages, capabilities: Capabilities, version: String = ""
    ) {
        self.id = id
        self.displayName = displayName
        self.location = location
        self.requirements = requirements
        self.languages = languages
        self.capabilities = capabilities
        self.version = version
    }
}

public enum EngineAvailability: Sendable, Equatable {
    case available
    case unavailable(reason: String)
}
