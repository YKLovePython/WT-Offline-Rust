// Registration page for a local WT-Offline account. Ported from WT-Offline
// (`apps/server/src/web-ui/web/register.js`, AGPL-3.0-or-later).
const en = {
  title: 'Create a local account',
  login: 'Login',
  password: 'Password',
  confirm: 'Confirm password',
  nick: 'Nickname',
  create: 'Create account',
  created: 'Account created. Return to the game to sign in.',
  mismatch: 'The passwords do not match.',
  'already-registered': 'An account with this login already exists.',
  'invalid-login': 'Enter a login without spaces.',
  'invalid-password': 'Enter a password.',
  'invalid-nick': 'Enter a nickname with up to 16 characters.',
  'invalid-input': 'Enter a login, a password and a nickname.',
  'method': 'The request method is not allowed.',
  origin: 'Open this page from the local server address.',
  failed: 'The account could not be created.',
};

const zh = {
  title: '注册本地账号',
  login: '登录账号',
  password: '密码',
  confirm: '确认密码',
  nick: '昵称',
  create: '注册',
  created: '账号已注册。请返回游戏登录。',
  mismatch: '两次输入的密码不一致。',
  'already-registered': '该登录账号已注册。',
  'invalid-login': '登录账号不能包含空格。',
  'invalid-password': '请输入密码。',
  'invalid-nick': '请输入最多 16 个字符的昵称。',
  'invalid-input': '请填写登录账号、密码和昵称。',
  method: '不允许使用该请求方式。',
  origin: '请从本地服务器地址打开此页面。',
  failed: '无法注册本地账号。',
};

const language = new URLSearchParams(location.search).get('skin_lang') || navigator.language;
const chinese = language.toLowerCase().startsWith('zh');
const text = chinese ? zh : en;
document.documentElement.lang = chinese ? 'zh-CN' : 'en';
document.title = text.title;
for (const element of document.querySelectorAll('[data-text]')) {
  element.textContent = text[element.dataset.text] || element.textContent;
}

const form = document.getElementById('register');
const result = document.getElementById('result');
const submit = form.querySelector('button[type=submit]');

function show(message, success) {
  result.className = success ? 'notice ok' : 'notice err';
  result.textContent = message;
}

form.addEventListener('submit', async (event) => {
  event.preventDefault();
  const fields = new FormData(form);
  const login = fields.get('login');
  const password = fields.get('password');
  const nick = fields.get('nick');
  if (password !== fields.get('confirmation')) {
    show(text.mismatch, false);
    return;
  }
  submit.disabled = true;
  try {
    const response = await fetch(form.action, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ login, password, nick }),
    });
    const body = await response.json();
    if (response.ok) {
      form.reset();
      form.hidden = true;
      show(text.created, true);
    } else {
      show(text[body.error] || text.failed, false);
    }
  } catch {
    show(text.failed, false);
  } finally {
    submit.disabled = false;
  }
});
