const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const os = require('node:os');
const {chromium} = require(process.env.PLAYWRIGHT_MODULE || 'playwright');

const origin = process.env.BUILDER_URL || 'http://127.0.0.1:8003';
const file = (name, text) => ({name, mimeType: 'text/plain', buffer: Buffer.from(text)});
const methane = `Methane
  test

  5  4  0  0  0  0            999 V2000
    0.0000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
    0.6290    0.6290    0.6290 H   0  0  0  0  0  0  0  0  0  0  0  0
   -0.6290   -0.6290    0.6290 H   0  0  0  0  0  0  0  0  0  0  0  0
   -0.6290    0.6290   -0.6290 H   0  0  0  0  0  0  0  0  0  0  0  0
    0.6290   -0.6290   -0.6290 H   0  0  0  0  0  0  0  0  0  0  0  0
  1  2  1  0
  1  3  1  0
  1  4  1  0
  1  5  1  0
M  END
$$$$
`;
const batch = file('batch.sdf', methane.repeat(2));
const project = file('ligands.toml', `format_version=3
[[components.selections]]
file="batch.sdf"
models=[2]
ligand_selection="all"
[assembly]
add_solvent=false
`);
const membrane = file('membrane.toml', `format_version=2
[membrane]
lipid_weights=[{id="POPC", lower=35, upper=65}]
normalization="total"
size_nm=7.5
xy_margin_nm=2.5
[assembly]
add_solvent=true
water_clearance_nm=1.7
waters_per_lipid=72
salt="KCl"
concentration_molar=0.27
neutralize=false
`);

async function main() {
    assert.equal((await (await fetch(origin+'/api/health')).json()).mode, 'local');
    const browser = await chromium.launch({executablePath: process.env.CHROMIUM_EXECUTABLE, args:['--enable-unsafe-swiftshader']});
    const fixture = await fs.mkdtemp(path.join(os.tmpdir(), 'molar-project-'));
    async function folder(name, ...files) {
        const dir = path.join(fixture, name);
        await fs.mkdir(dir);
        for (const file of files) {
            const target = path.join(dir, file.name);
            await fs.mkdir(path.dirname(target), {recursive:true});
            await fs.writeFile(target, file.buffer);
        }
        return dir;
    }
    try {
        const context = await browser.newContext();
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        await page.addInitScript(() => { window.showDirectoryPicker = undefined; });
        await page.goto(origin);
        await page.locator('#folder-upload-note:visible').waitFor();
        await page.getByRole('button',{name:'Load structure...'}).waitFor();
        assert.deepEqual(await page.locator('.project-heading button').evaluateAll(buttons => buttons.map(b => b.getAttribute('aria-label'))), ['Load project', 'Save project']);
        const load = page.locator('#load-project-file');
        const status = page.locator('.project-file-status');
        await load.setInputFiles(await folder('membrane', membrane));
        await status.getByText('Loaded membrane.toml.').waitFor();
        await page.locator('[data-page=membrane]').click();
        assert.equal(await page.locator('#cell-size').inputValue(),'7.5');
        assert.equal(await page.locator('#POPC-inner').inputValue(),'35');
        await page.locator('[data-page=solvent]').click();
        assert.equal(await page.locator('#assembly-salt').inputValue(),'KCl');
        assert.equal(await page.locator('#salt-concentration').inputValue(),'0.27');
        assert.equal(await page.locator('#neutralize-system').isChecked(),false);
        await page.locator('#salt-concentration').fill('0.31');
        const saving = page.waitForEvent('download');
        await page.getByRole('button',{name:'Save project'}).click();
        const saved = await saving;
        const text = await fs.readFile(await saved.path(),'utf8');
        assert.match(text,/concentration_molar = 0\.31/);
        await page.locator('#salt-concentration').fill('0.5');
        await load.setInputFiles(await folder('saved', file('saved.toml', text)));
        await status.getByText('Loaded saved.toml.').waitFor();
        assert.equal(new URL(page.url()).hash,'#solvent');
        assert.equal(await page.locator('#salt-concentration').inputValue(),'0.31');
        await load.setInputFiles(await folder('missing', project));
        await status.getByText('File not found: batch.sdf').waitFor();
        assert.equal(new URL(page.url()).hash,'#solvent');
        assert.equal(await page.getByRole('button', {name:/Choose (folder|files)/}).count(), 0);
        await load.setInputFiles(await folder('ligands', project, batch));
        await status.getByText('Loaded ligands.toml.').waitFor();
        const savingLigands = page.waitForEvent('download');
        await page.getByRole('button',{name:'Save project'}).click();
        const recipe = await fs.readFile(await (await savingLigands).path(),'utf8');
        assert.match(recipe,/file = "batch.sdf"/);
        assert.doesNotMatch(recipe,/V2000/);
        await status.getByText('Project TOML saved.').waitFor();
        await load.setInputFiles(await folder('again', file('again.toml', recipe), batch));
        await status.getByText('Loaded again.toml.').waitFor();
        // Preexisting inputs with the same basename cannot mask a missing or inaccessible reference.
        const folderPage = await context.newPage();
        await folderPage.goto(origin);
        const multi = await folder('multiple', membrane, project, batch);
        await folderPage.locator('#load-project-file').setInputFiles(multi);
        await folderPage.getByLabel('Project file').selectOption('ligands.toml');
        await folderPage.getByText('Loaded ligands.toml.').waitFor();
        const nested = await folder('nested', file('input/recipe.toml', project.buffer), file('input/batch.sdf', batch.buffer));
        await folderPage.locator('#load-project-file').setInputFiles(nested);
        await folderPage.getByText('Loaded input/recipe.toml.').waitFor();
        const wrong = await folder('wrong', file('input/recipe.toml', project.buffer), file('elsewhere/batch.sdf', batch.buffer));
        await folderPage.locator('#load-project-file').setInputFiles(wrong);
        await folderPage.getByText('File not found: batch.sdf').waitFor();
        const absolute = file('absolute.toml', project.buffer.toString().replace('file="batch.sdf"', 'file="/other/batch.sdf"'));
        await folderPage.locator('#load-project-file').setInputFiles(await folder('absolute', absolute, batch));
        await folderPage.getByText(/cannot resolve the absolute path/).waitFor();
        const native = await context.newPage();
        await native.addInitScript(() => {
            window.showDirectoryPicker = async ({mode}) => {
                if (mode !== 'read') throw Error('Expected read-only access');
                return navigator.storage.getDirectory();
            };
        });
        await native.goto(origin);
        await native.getByRole('button', {name:'Load project'}).waitFor();
        assert.equal(await native.locator('#folder-upload-note').isVisible(), false);
        await native.evaluate(async ([recipe, molecule]) => {
            const root = await navigator.storage.getDirectory();
            for (const [name, data] of [['ligands.toml', recipe], ['batch.sdf', molecule], ['unrelated.sdf', 'unused']]) {
                const handle = await root.getFileHandle(name, {create:true});
                const stream = await handle.createWritable();
                await stream.write(data);
                await stream.close();
            }
            window.openedFiles = [];
            const getFile = FileSystemFileHandle.prototype.getFile;
            FileSystemFileHandle.prototype.getFile = function() {
                window.openedFiles.push(this.name);
                return getFile.call(this);
            };
        }, [project.buffer.toString(), batch.buffer.toString()]);
        const uploads = [];
        native.on('request', req => {
            if (req.url().includes('/api/upload/')) uploads.push(req.headers()['x-filename']);
        });
        await native.getByRole('button', {name:'Load project'}).click();
        await native.getByText('Loaded ligands.toml.').waitFor();
        assert.deepEqual(await native.evaluate(() => window.openedFiles), ['ligands.toml','batch.sdf']);
        assert.deepEqual(uploads, ['batch.sdf']);
        assert.deepEqual(errors,[]);
        console.log('Passed project save/load, TOML-relative directory lookup and restored settings.');
    } finally { await browser.close(); await fs.rm(fixture, {recursive:true, force:true}); }
}

main().catch(error => {console.error(error); process.exitCode=1;});
