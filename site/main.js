const translations = [...document.querySelectorAll('[data-zh]')]
  .map(node => ({ node, english: node.innerHTML }));
const translatedAttributes = [
  ['alt', 'data-alt-zh'],
  ['aria-label', 'data-aria-label-zh'],
].flatMap(([name, translation]) => [...document.querySelectorAll(`[${translation}]`)]
  .map(node => ({
    node, name, english: node.getAttribute(name), chinese: node.getAttribute(translation),
  })));
const languageButton = document.getElementById('language');
const query = new URLSearchParams(location.search);
let chinese = query.get('lang') === 'zh'
  || (!query.has('lang') && navigator.language.toLowerCase().startsWith('zh'));

function applyLanguage() {
  document.documentElement.lang = chinese ? 'zh-Hans' : 'en';
  document.title = chinese ? 'XRack · 原生界面与交互式 3D' : 'XRack · Native UI and interactive 3D';
  for (const { node, english } of translations) {
    if (chinese) node.textContent = node.dataset.zh;
    else node.innerHTML = english;
  }
  for (const attribute of translatedAttributes) {
    attribute.node.setAttribute(attribute.name, chinese ? attribute.chinese : attribute.english);
  }
  for (const status of document.querySelectorAll('.copy-status')) status.textContent = '';
  languageButton.lang = chinese ? 'en' : 'zh-Hans';
  languageButton.textContent = chinese ? 'English' : '中文';
  languageButton.setAttribute('aria-label', chinese ? 'Switch to English' : '切换到中文');
}

languageButton.addEventListener('click', () => {
  chinese = !chinese;
  const url = new URL(location.href);
  url.searchParams.set('lang', chinese ? 'zh' : 'en');
  history.replaceState(null, '', url);
  applyLanguage();
});
applyLanguage();

let count = 0;
const countOutput = document.getElementById('count');
const doubledOutput = document.getElementById('doubled');
const increment = document.getElementById('increment');
const reset = document.getElementById('reset');
function renderCounter() {
  countOutput.value = count;
  doubledOutput.value = count * 2;
}
increment.disabled = false;
reset.disabled = false;
increment.addEventListener('click', () => {
  count += 1;
  renderCounter();
});
reset.addEventListener('click', () => {
  count = 0;
  renderCounter();
});

const sceneTabs = document.querySelector('.scene-tabs');
const scenes = [...sceneTabs.querySelectorAll('[role="tab"]')].map(tab => {
  const panel = document.getElementById(tab.getAttribute('aria-controls'));
  panel.setAttribute('role', 'tabpanel');
  panel.setAttribute('aria-labelledby', tab.id);
  panel.tabIndex = 0;
  return { tab, panel };
});

function selectScene(selected) {
  scenes.forEach(({ tab, panel }, index) => {
    const active = index === selected;
    tab.setAttribute('aria-selected', String(active));
    tab.tabIndex = active ? 0 : -1;
    panel.hidden = !active;
  });
}

scenes.forEach(({ tab }, index) => {
  tab.addEventListener('click', () => selectScene(index));
  tab.addEventListener('keydown', event => {
    const last = scenes.length - 1;
    let next;
    switch (event.key) {
      case 'ArrowLeft': next = index === 0 ? last : index - 1; break;
      case 'ArrowRight': next = index === last ? 0 : index + 1; break;
      case 'Home': next = 0; break;
      case 'End': next = last; break;
      default: return;
    }
    event.preventDefault();
    selectScene(next);
    scenes[next].tab.focus();
  });
});
selectScene(0);
sceneTabs.hidden = false;

for (const button of document.querySelectorAll('[data-copy]')) {
  const command = document.getElementById(button.dataset.copy);
  const status = button.closest('.terminal, .scene-copy').querySelector('.copy-status');
  button.disabled = !navigator.clipboard;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(command.textContent);
      status.textContent = chinese ? '命令已复制' : 'Command copied.';
    } catch {
      status.textContent = chinese ? '请选中命令并手动复制。' : 'Select the command to copy it manually.';
    }
  });
}
