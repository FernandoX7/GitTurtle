// The commands are selectable HTML even when the clipboard is unavailable.
const SVG_NS = 'http://www.w3.org/2000/svg';
const canCopy = window.isSecureContext && typeof navigator.clipboard?.writeText === 'function';

function createSvgIcon(kind) {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('width', '14');
  svg.setAttribute('height', '14');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  if (kind === 'check') {
    const path = document.createElementNS(SVG_NS, 'path');
    path.setAttribute('d', 'M5 13l4 4L19 7');
    svg.append(path);
  } else {
    const rect = document.createElementNS(SVG_NS, 'rect');
    rect.setAttribute('x', '9');
    rect.setAttribute('y', '9');
    rect.setAttribute('width', '11');
    rect.setAttribute('height', '11');
    rect.setAttribute('rx', '2');
    const path = document.createElementNS(SVG_NS, 'path');
    path.setAttribute('d', 'M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1');
    svg.append(rect, path);
  }
  return svg;
}

const commands = document.querySelectorAll('.guide-copy pre > code');
commands.forEach((code, index) => {
  const pre = code.parentElement;
  if (!pre) return;
  const rawLabel = (pre.dataset.label || '').trim();
  if (!canCopy && !rawLabel) return;

  const toolbar = document.createElement('div');
  toolbar.className = 'command-tools';

  const label = document.createElement('span');
  label.className = 'command-label';
  label.textContent = rawLabel || 'Command';
  toolbar.append(label);

  if (canCopy) {
    const status = document.createElement('span');
    status.className = 'command-status sr-only';
    status.setAttribute('role', 'status');

    const copy = document.createElement('button');
    copy.type = 'button';
    copy.className = 'command-copy';

    let icon = createSvgIcon('copy');
    const text = document.createElement('span');
    text.className = 'command-copy-text';
    text.textContent = 'Copy';

    const copyAriaLabel = rawLabel ? `Copy ${rawLabel}` : `Copy command block ${index + 1}`;
    const copiedAriaLabel = rawLabel ? `Copied ${rawLabel}` : `Copied command block ${index + 1}`;
    copy.setAttribute('aria-label', copyAriaLabel);
    copy.append(icon, text);

    let resetTimer = null;
    copy.addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(code.textContent.replace(/\n$/, ''));
        if (resetTimer !== null) {
          clearTimeout(resetTimer);
        }
        copy.classList.add('is-copied');
        const checkIcon = createSvgIcon('check');
        icon.replaceWith(checkIcon);
        icon = checkIcon;
        text.textContent = 'Copied';
        copy.setAttribute('aria-label', copiedAriaLabel);
        status.textContent = 'Copied';
        resetTimer = setTimeout(() => {
          resetTimer = null;
          copy.classList.remove('is-copied');
          const copyIcon = createSvgIcon('copy');
          icon.replaceWith(copyIcon);
          icon = copyIcon;
          text.textContent = 'Copy';
          copy.setAttribute('aria-label', copyAriaLabel);
          status.textContent = '';
        }, 2000);
      } catch {
        status.textContent = 'Clipboard unavailable. Select the command and copy it manually.';
      }
    });

    toolbar.append(status, copy);
  }

  pre.classList.add('has-command-tools');
  pre.before(toolbar);
});
