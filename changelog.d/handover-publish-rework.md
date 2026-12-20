- An area handed over keeps a record of who it came from (`exports/<name>.handover.json`, every earlier owner in order), and its
  publish, module publish and Try on dev send it (`handed_from`), so the review service takes the earlier owners' published tiles
  as the new owner's and lets the publish of a live area through as a rework.
