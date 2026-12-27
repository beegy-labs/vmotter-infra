<script>
  let { children, inset = false, roomy = false } = $props();
</script>

<dl class:inset class:roomy>
  {@render children()}
</dl>

<style>
  dl {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 9rem), 1fr));
    margin: 0 0 1rem;
    background: white;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .inset { margin: 1rem; }
  dl > :global(div) {
    padding: .75rem 1rem;
    box-shadow: 0 0 0 1px var(--line);
    overflow-wrap: anywhere;
  }
  dl :global(dt) { color: var(--muted); font-size: .8125rem; }
  dl :global(dd) { margin: .2rem 0 0; font-weight: 700; font-size: 1.125rem; }
  .roomy {
    grid-template-columns: none;
    grid-auto-flow: column;
    grid-auto-columns: minmax(0, 1fr);
    align-items: center;
    min-height: 97px;
    margin-bottom: 20px;
    padding-block: 16px;
  }
  .roomy > :global(div) { padding: 0 clamp(8px, 1.7vw, 24px); box-shadow: none; }
  .roomy > :global(div + div) { border-inline-start: 1px solid var(--line); }
  .roomy :global(dt) { font-size: 13px; }
  .roomy :global(dd) { font-size: clamp(19px, 2vw, 26px); line-height: 1.2; }
</style>
