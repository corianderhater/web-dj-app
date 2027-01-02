/** What the web parts of the interface show. */
class Reactive {
  /** Whether the user has allowed controllers. */
  midi = $state(false)
  /** Rises when recordings are finished or deleted. */
  recordings = $state(0)
  /** Whether the list of recordings is open. */
  listing = $state(false)
}
export const reactive = new Reactive()
