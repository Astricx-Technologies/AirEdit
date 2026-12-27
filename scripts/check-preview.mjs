// Exercise the local gallery's event handlers without launching a browser.
// Load only the checked-in template code. The capture directory supplies data.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { runInNewContext } from 'node:vm';

const root = process.argv[2] || 'dist/airedit-preview/native';
const read = name => readFileSync(join(root, name), 'utf8');
const source = readFileSync(new URL('preview-gallery.html', import.meta.url), 'utf8');
const script = html => html.match(/<script>([\s\S]*?)<\/script>/)[1];
const html = read('index.html');
const platform = html.match(/<title>AirEdit · (macOS|Mac|Linux|Windows) preview<\/title>/)?.[1];
assert.ok(platform, 'Missing platform label');
const template = source.replaceAll('{{PLATFORM}}', platform === 'Mac' ? 'macOS' : platform);
const icon = readFileSync(new URL('../assets/app-icon/airedit-64.png', import.meta.url), 'base64');
assert.ok(html.includes('src="data:image/png;base64,' + icon + '"'), 'Stale AirEdit branding');
assert.equal(script(html), script(template), 'Regenerate the gallery after changing its template');
const options = Array.from(html.matchAll(/<option value="([a-z0-9-]+)">([^<]*)<\/option>/g),
    ([, value, text]) => ({value, text}));
const images = new Set([...read('index.md').matchAll(/\]\(([^)]+\.png)\)/g)].map(m => m[1]));
assert.ok(options.length);
assert.equal(images.size, 2 * options.length);

function openGallery(hash = '') {
    const element = () => ({classList:{toggle(){}}, style:{}, scrollTo(){},
        setAttribute(key, value) { this[key] = value; }});
    const controls = Object.fromEntries(Array.from(template.matchAll(/ id="([^"]+)"/g),
        ([, id]) => [id, element()]));
    const location = {hash, replace(url){ this.hash = url; }};
    let keyDown;
    controls.view = {
        options, length: options.length, selectedIndex: 0,
        get value() { return options[this.selectedIndex].value; },
        set value(key) { this.selectedIndex = options.findIndex(o => o.value === key); },
        get selectedOptions() { return [options[this.selectedIndex]]; }
    };
    const document = {documentElement: element(), getElementById: id => controls[id],
        addEventListener(name, callback){ if(name === 'keydown') keyDown = callback; }};
    runInNewContext(script(template), {location, document, devicePixelRatio: 2});
    return {...controls, location, press(key, target) {keyDown({key, target, preventDefault(){}});}};
}

const menu = openGallery();
const has = name => options.some(o => o.value === name);
const initial = has('workspace') ? 'workspace' : options[0].value;
const previous = options[(options.findIndex(o => o.value === initial) + options.length - 1) % options.length].value;
const narrow = has('small-settings') ? 'small-settings' : options.at(-1).value;
assert.equal(menu.screen.src, initial + '-white.png');
for (let n = 0; n < options.length; n++) {
    for (const theme of ['slate','white']) {
        menu[theme].onclick();
        const file = menu.view.value + '-' + theme + '.png';
        assert.equal(menu.screen.src, file);
        assert.equal(menu.original.href, file);
        assert.ok(existsSync(join(root,file)) && images.delete(file), file);
        assert.equal(menu[theme]['aria-pressed'], 'true');
    }
    menu.next.onclick();
}
assert.equal(images.size, 0);
assert.equal(menu.screen.src, initial + '-white.png');
menu.press('ArrowLeft',menu.view);
assert.equal(menu.screen.src, initial + '-white.png');
menu.press('ArrowLeft');
menu.press('t');
assert.equal(menu.screen.src, previous + '-slate.png');
menu.screen.naturalWidth = 2360;
menu.press('z');
assert.equal(menu.screen.style.width, '1180px');
menu.view.value = narrow;
menu.view.onchange();
menu.screen.naturalWidth = 1580;
menu.screen.onload();
assert.equal(menu.screen.style.width,'790px');
menu.press('z');
assert.equal(menu.screen.style.width,'');
assert.equal(menu.location.hash, '#' + narrow + '-slate');
assert.equal(openGallery(menu.location.hash).screen.src, narrow + '-slate.png');
console.log('Verified gallery navigation and both themes for',options.length,'views');
