- **An export no longer waits unseen**: a check, an export or an import waiting for its turn no longer stops the editor's
  other requests (an export job's progress among them); a waiting export job says what it waits behind and for how long; the
  shared texture hak is built on every core, as a step of its own; and `serve` logs each wait and step with the time.
