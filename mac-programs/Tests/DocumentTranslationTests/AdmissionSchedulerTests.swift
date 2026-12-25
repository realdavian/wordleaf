import Testing

@testable import DocumentTranslation

@Suite struct AdmissionSchedulerTests {
    @Test func fillsEveryPlace() {
        let scheduler = AdmissionScheduler(paragraphsAtOnce: 3, maximumHeldTokens: 10_000)

        #expect(scheduler.admissionCount(activeReservations: [], queuedReservations: [10, 10, 10, 10]) == 3)
        #expect(scheduler.admissionCount(activeReservations: [10], queuedReservations: [10, 10, 10]) == 2)
        #expect(scheduler.admissionCount(activeReservations: [10, 10, 10], queuedReservations: [10]) == 0)
        #expect(scheduler.admissionCount(activeReservations: [], queuedReservations: [10]) == 1)
    }

    @Test func holdsNoMoreThanRowsTimesTheLongestReservation() {
        let scheduler = AdmissionScheduler(paragraphsAtOnce: 8, maximumHeldTokens: 500)

        // Three rows as wide as the longest one would hold 600 tokens.
        #expect(scheduler.admissionCount(activeReservations: [200], queuedReservations: [10, 10]) == 1)
        #expect(scheduler.admissionCount(activeReservations: [], queuedReservations: [100, 100, 100, 100, 100, 100]) == 5)
    }

    @Test func aLongerNewcomerWidensEveryRow() {
        let scheduler = AdmissionScheduler(paragraphsAtOnce: 8, maximumHeldTokens: 500)

        #expect(scheduler.admissionCount(activeReservations: [10, 10], queuedReservations: [200]) == 0)
    }

    @Test func staysInQueueOrder() {
        let scheduler = AdmissionScheduler(paragraphsAtOnce: 8, maximumHeldTokens: 500)

        #expect(scheduler.admissionCount(activeReservations: [100], queuedReservations: [400, 10]) == 0)
    }
}
