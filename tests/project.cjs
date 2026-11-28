const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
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
    try {
        const context = await browser.newContext();
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        await page.goto(origin);
        await page.getByRole('button',{name:'Load structure...'}).waitFor();
        const load = page.locator('#load-project-file');
        const status = page.locator('.project-file-status');
        await load.setInputFiles(membrane);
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
        await load.setInputFiles(file('saved.toml',text));
        await status.getByText('Loaded saved.toml.').waitFor();
        assert.equal(new URL(page.url()).hash,'#solvent');
        assert.equal(await page.locator('#salt-concentration').inputValue(),'0.31');
        await load.setInputFiles(project);
        await page.getByText('Select the project inputs: batch.sdf').waitFor();
        await page.locator('#project-input-files').setInputFiles(batch);
        await status.getByText('Loaded ligands.toml.').waitFor();
        const savingLigands = page.waitForEvent('download');
        await page.getByRole('button',{name:'Save project'}).click();
        const recipe = await fs.readFile(await (await savingLigands).path(),'utf8');
        assert.match(recipe,/file = "batch.sdf"/);
        assert.doesNotMatch(recipe,/V2000/);
        await status.getByText('Project TOML saved.').waitFor();
        await load.setInputFiles(file('again.toml',recipe));
        await status.getByText('Loaded again.toml.').waitFor();
        // Give the browser a real directory handle, then load in a new tab with no open inputs.
        const folderPage = await page.context().newPage();
        await folderPage.goto(origin);
        await folderPage.evaluate(async data => {
            const folder = await navigator.storage.getDirectory();
            const handle = await folder.getFileHandle('batch.sdf', {create: true});
            const out = await handle.createWritable();
            await out.write(data);
            await out.close();
            window.showDirectoryPicker = async () => folder;
        }, methane.repeat(2));
        await folderPage.locator('#load-project-file').setInputFiles(project);
        await folderPage.getByRole('button', {name: 'Choose folder…'}).click();
        await folderPage.getByText('Loaded ligands.toml.').waitFor();
        await folderPage.reload();
        await folderPage.locator('#load-project-file').setInputFiles(project);
        await folderPage.getByText('Loaded ligands.toml.').waitFor();
        assert.deepEqual(errors,[]);
        console.log('Passed project save/load, automatic input reuse and restored settings.');
    } finally { await browser.close(); }
}

main().catch(error => {console.error(error); process.exitCode=1;});
