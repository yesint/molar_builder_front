const assert = require('node:assert/strict');
const {chromium} = require(process.env.PLAYWRIGHT_MODULE || 'playwright');

const origin = process.env.BUILDER_URL || 'http://127.0.0.1:8003';
const config = {command: 'uvx', args: ['molar-builder-mcp']};

(async () => {
    const browser = await chromium.launch({executablePath: process.env.CHROMIUM_EXECUTABLE});
    try {
        const page = await browser.newPage({permissions: ['clipboard-read', 'clipboard-write']});
        await page.goto(origin);
        const link = page.getByRole('link', {name: 'AI integration'});
        assert.equal(await link.getAttribute('href'), '/mcp');
        const opened = page.waitForEvent('popup');
        await link.click();
        const guide = await opened;
        await guide.waitForLoadState();
        assert.equal(guide.url(), origin + '/mcp');
        const vscode = new URL(await guide.locator('#vscode').getAttribute('href'));
        assert.equal(vscode.protocol + vscode.pathname, 'vscode:mcp/install');
        assert.deepEqual(JSON.parse(decodeURIComponent(vscode.search.slice(1))), {name: 'molar-builder', ...config});
        const cursor = new URL(await guide.locator('#cursor').getAttribute('href'));
        assert.equal(cursor.protocol + '//' + cursor.host + cursor.pathname, 'cursor://anysphere.cursor-deeplink/mcp/install');
        assert.equal(cursor.searchParams.get('name'), 'molar-builder');
        assert.deepEqual(JSON.parse(Buffer.from(cursor.searchParams.get('config'), 'base64').toString()), config);
        await guide.locator('summary').evaluateAll(nodes => nodes.forEach(node => node.click()));
        for (const width of [320, 1280]) {
            await guide.setViewportSize({width, height: 800});
            assert.ok(await guide.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
        }
        const commands = guide.locator('.command');
        assert.equal(await commands.count(), 4);
        for (const row of await commands.all()) {
            await row.locator('button').click();
            await row.getByText('Copied', {exact: true}).waitFor();
            assert.equal(await guide.evaluate(() => navigator.clipboard.readText()), await row.locator('code').textContent());
        }
        await guide.getByRole('link', {name: 'service terms'}).click();
        await guide.locator('#submission-fee').waitFor({state: 'visible'});
        console.log('Passed navigation, editor links, narrow and wide layouts, copy buttons and the service terms link.');
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
