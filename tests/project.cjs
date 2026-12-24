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
const serine = file('serine.pdb', `ATOM      1  N   SER A   1       0.000   0.000   0.000  1.00  0.00           N
ATOM      2  CA  SER A   1       1.450   0.000   0.000  1.00  0.00           C
ATOM      3  C   SER A   1       2.000   1.400   0.000  1.00  0.00           C
ATOM      4  O   SER A   1       1.350   2.400   0.000  1.00  0.00           O
ATOM      5  CB  SER A   1       2.000  -0.700   1.200  1.00  0.00           C
ATOM      6  OG  SER A   1       3.400  -0.750   1.200  1.00  0.00           O
END
`);
const project = file('ligands.toml', `format_version=3
[[components.selections]]
file="batch.sdf"
models=[2]
ligand_selection="all"
[assembly]
add_solvent=false
`);
const membrane = file('membrane.toml', `format_version=3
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
        const openProject = page.getByRole('button', {name:'Load project'});
        const folderTip = page.locator('#folder-upload-note');
        await openProject.waitFor();
        assert.equal(await folderTip.isVisible(), false);
        await openProject.hover();
        await folderTip.waitFor();
        await page.mouse.move(0, 0);
        await folderTip.waitFor({state:'hidden'});
        await page.getByRole('button', {name:'Save project'}).focus();
        await page.keyboard.press('Shift+Tab');
        await folderTip.waitFor();
        await page.keyboard.press('Escape');
        await folderTip.waitFor({state:'hidden'});
        await page.getByRole('button',{name:'Load structure...'}).waitFor();
        assert.deepEqual(await page.locator('.project-heading button:visible').evaluateAll(buttons => buttons.map(b => b.getAttribute('aria-label'))), ['Load project', 'Save project']);
        const load = page.locator('#load-project-file');
        const status = page.locator('.project-file-status');
        for (const version of [1, 2]) {
            const old = file('old.toml', membrane.buffer.toString().replace('format_version=3', 'format_version='+version));
            await load.setInputFiles(await folder('old'+version, old));
            await status.getByText('Expected format_version = 3.').waitFor();
        }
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
        assert.match(text,/^format_version = 3$/m);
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
        const broken = await context.newPage();
        await broken.addInitScript(() => { window.showDirectoryPicker = undefined; });
        await broken.goto(origin);
        const fragment = file('broken.pdb', serine.buffer.toString().replace('END\n', '') +
            serine.buffer.toString().replaceAll('SER A   1', 'SER A   5').replace('0.000   0.000   0.000','9.000   0.000   0.000'));
        await broken.locator('#structure-file').setInputFiles(fragment);
        await broken.locator('#partition-system:enabled').click();
        const policy = broken.locator('#missing-residues');
        assert.equal(await policy.inputValue(), 'alphafold');
        assert.match(await broken.locator('#chain-gaps').innerText(), /Chain A · residues 2–4/);
        await policy.selectOption('error');
        assert.equal(await broken.locator('#build-protein').isDisabled(), true);
        const savingBroken = broken.waitForEvent('download');
        await broken.getByRole('button',{name:'Save project'}).click();
        const stopped = await fs.readFile(await (await savingBroken).path(),'utf8');
        assert.match(stopped,/missing_residues = "error"/);
        await policy.selectOption('alphafold');
        assert.equal(await broken.locator('#build-protein').isEnabled(), true);
        await broken.locator('#load-project-file').setInputFiles(
            await folder('gaps', file('gaps.toml', stopped), fragment));
        await broken.getByText('Loaded gaps.toml.').waitFor();
        assert.equal(await policy.inputValue(), 'error');
        assert.equal(await broken.locator('#build-protein').isDisabled(), true);
        await broken.close();
        const mixed = await context.newPage();
        await mixed.goto(origin);
        await mixed.locator('#structure-file').setInputFiles(serine);
        await mixed.locator('#partition-system:enabled').click();
        await mixed.locator('#add-ptm').click();
        await mixed.locator('#ptm-add').click();
        await mixed.locator('#orient-protein').uncheck();
        await mixed.locator('#build-protein').click();
        await mixed.locator('[data-page=load]').click();
        await mixed.locator('#ligand-files').setInputFiles(batch);
        await mixed.getByLabel('mol 1', {exact:true}).uncheck();
        async function checkProtein() {
            await mixed.locator('[data-page=proteins]').click();
            await mixed.locator('#protein-ready:visible').waitFor();
            assert.match(await mixed.locator('#protein-ptms').innerText(), /SER A:1.*phosphate -2/);
            assert.equal(await mixed.locator('#orient-protein').isChecked(), false);
        }
        await checkProtein();
        const saveDraft = mixed.waitForEvent('download');
        await mixed.getByRole('button', {name:'Save project'}).click();
        const draft = await fs.readFile(await (await saveDraft).path());
        await mixed.getByText('Project TOML saved.').waitFor();
        await mixed.locator('#load-project-file').setInputFiles(await folder('mixed', file('mixed.toml', draft), serine, batch));
        await mixed.getByText('Loaded mixed.toml.').waitFor();
        await checkProtein();
        await mixed.locator('[data-page=load]').click();
        await mixed.getByLabel('mol 1', {exact:true}).check();
        await mixed.getByLabel('mol 2', {exact:true}).uncheck();
        const repartition = mixed.waitForResponse(r => r.url().endsWith('/api/partition'));
        await mixed.locator('#partition-system').click();
        assert.equal((await (await repartition).json()).ligands.length, 1);
        await checkProtein();
        await mixed.locator('[data-page=load]').click();
        await mixed.getByRole('button', {name:'Remove batch.sdf'}).click();
        await checkProtein();
        await mixed.locator('[data-page=load]').click();
        await mixed.getByLabel('Chain A', {exact:true}).uncheck();
        assert.equal(await mixed.locator('#protein-ptms .protein-item').count(), 0);
        assert.equal(await mixed.locator('#protein-ready').isVisible(), false);
        await mixed.close();
        // Preexisting inputs with the same basename cannot mask a missing or inaccessible reference.
        const folderPage = await context.newPage();
        await folderPage.goto(origin);
        const multi = await folder('multiple', membrane, project, batch);
        await folderPage.locator('#load-project-file').setInputFiles(multi);
        await folderPage.getByLabel('Project file').selectOption('ligands.toml');
        await folderPage.getByText('Loaded ligands.toml.').waitFor();
        for (const [name, count, species] of [
            ['marrink-plasma-membrane', 19239, 63], ['levental-cyto-plus', 3140, 12],
        ]) {
            const filename = name + '.toml';
            const declaration = await fs.readFile(path.join(__dirname, '../examples', filename), 'utf8');
            await folderPage.locator('#load-project-file').setInputFiles(await folder(name, file(filename, declaration)));
            const warning = folderPage.getByRole('alertdialog', {name:'Membrane import warning'});
            const warningText = 'Imported the ' + count + '-lipid composition';
            await warning.getByText(warningText, {exact:false}).waitFor();
            assert.equal(await folderPage.locator('.project-file-status').textContent(), '');
            if (name === 'marrink-plasma-membrane') {
                await warning.getByRole('button', {name:'OK'}).click();
            } else {
                await folderPage.keyboard.press('Escape');
            }
            await warning.waitFor({state:'hidden'});
            assert.equal(await folderPage.locator('input[aria-label$="inner mole percentage"]').count(), species);
        }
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
